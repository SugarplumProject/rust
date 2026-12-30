//! Finding the software update in an installer.

use std::fs::File;
use std::io::Read;
use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::sync::Arc;

use plist::Value;
use zip::CompressionMethod;
use zip::ZipArchive;
use zip::result::ZipError;

use crate::error::{Error, Result};
use crate::hfs::Volume;
use crate::release::MacOsVersion;
use crate::source::{self, Cursor, ReadAt, Source, slice};
use crate::update::{Contents, Entry, SoftwareUpdate};
use crate::{disk_image, partitions, payload};

const PART: &str = "the software update";

/// The folder of a `SharedSupport.dmg` that has the update for Macs. Others are for firmware.
const UPDATE_FOLDER: &str = "com_apple_MobileAsset_MacSoftwareUpdate";

const PAYLOADS: &str = "AssetData/payloadv2/payload.";

/// Far more than the property list that describes an update takes.
const MAX_INFO: u64 = 1 << 20;

type Zip = ZipArchive<Cursor>;

/// One of the files with a part of the system.
struct Payload {
    index: usize,
    /// How many bytes it has. In the zip file it can be compressed once more.
    size: u64,
    /// Its bytes, if it is not compressed in the zip file.
    stored: Option<Source>,
}

/// A macOS installer whose software update was found.
pub struct Installer {
    zip: Zip,
    version: MacOsVersion,
    payloads: Vec<Payload>,
}

/// Calls what reads the installer with the crates for its formats. A panic of one of them is an error like any other, because the
/// installer can be anything.
fn contain<T>(read: impl FnOnce() -> Result<T>) -> Result<T> {
    panic::catch_unwind(AssertUnwindSafe(read)).unwrap_or_else(|panic| {
        let message = panic
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| panic.downcast_ref::<&str>().copied());
        Err(Error::Bug(message.unwrap_or("no message").to_owned()))
    })
}

impl Installer {
    /// Opens an installer and finds the update in it. The file is only read. It can be any of these, whatever its name is:
    ///
    /// - `InstallAssistant.pkg`, as Apple's servers have it,
    /// - the `SharedSupport.dmg` in an installer app,
    /// - a USB stick that `createinstallmedia` made, or an image of one,
    /// - the zip file of the update itself.
    ///
    /// # Errors
    ///
    /// Any [`Error`] of what reads the installer, such as [`Error::NotAnInstaller`] or [`Error::Damaged`].
    pub fn open(path: &Path) -> Result<Self> {
        let source = source::open_file(path).map_err(Error::Read)?;
        contain(|| Self::find(&source))
    }

    /// The same for a file that is open, for a process that may not open it itself. It has to be a file or a block device, not a pipe,
    /// because it is read at any position.
    ///
    /// # Errors
    ///
    /// As for [`Installer::open`].
    pub fn from_file(file: File) -> Result<Self> {
        let source = source::from_file(file).map_err(Error::Read)?;
        contain(|| Self::find(&source))
    }

    /// The same for an installer that is not a file of its own.
    ///
    /// # Errors
    ///
    /// As for [`Installer::open`].
    pub fn from_source(source: Arc<dyn ReadAt>) -> Result<Self> {
        contain(|| Self::find(&source))
    }

    fn find(source: &Source) -> Result<Self> {
        if source.size() >= 4
            && source::read_array(&**source, 0).map_err(Error::reading(PART))? == *b"PK\x03\x04"
        {
            return Self::from_update(source)?
                .ok_or_else(|| Error::NotAnInstaller("the zip file is no macOS update".into()));
        }
        let mut volumes = volumes(source)?;
        if volumes.is_empty() {
            return Err(Error::NotAnInstaller(
                "it has no HFS+ volume, and is no disk image and no update".into(),
            ));
        }
        // Installation media have the disk image with the update in the installer app.
        for volume in &volumes {
            if let Some(image) = shared_support(volume)? {
                volumes = self::volumes(&image)?;
                break;
            }
        }
        for volume in &volumes {
            for update in updates(volume)? {
                if let Some(installer) = Self::from_update(&update)? {
                    return Ok(installer);
                }
            }
        }
        Err(Error::NotAnInstaller("it has no macOS update".into()))
    }

    /// The installer whose update is this zip file, or `None` if it has no payloads.
    fn from_update(source: &Source) -> Result<Option<Self>> {
        let mut zip = open_zip(source)?;
        let mut found = Vec::new();
        for index in 0..zip.len() {
            let name = zip.name_for_index(index).transpose().map_err(zip_error)?;
            // Others are for example payload.000.ecc.
            let number = name.as_deref().and_then(|name| name.strip_prefix(PAYLOADS));
            if number.is_some_and(|number| {
                !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
            }) {
                found.push(index);
            }
        }
        if found.is_empty() {
            return Ok(None);
        }
        let version = version(&mut zip)?;
        let mut payloads = Vec::new();
        for index in found {
            let file = zip.by_index_raw(index).map_err(zip_error)?;
            let stored = match (file.compression(), file.data_start()) {
                (CompressionMethod::Stored, Some(start)) => Some(
                    slice(source, start, file.compressed_size())
                        .map_err(|error| Error::damaged(PART, error.to_string()))?,
                ),
                _ => None,
            };
            payloads.push(Payload {
                index,
                size: file.size(),
                stored,
            });
        }
        Ok(Some(Self {
            zip,
            version,
            payloads,
        }))
    }
}

impl SoftwareUpdate for Installer {
    fn version(&self) -> &MacOsVersion {
        &self.version
    }

    fn payload_sizes(&self) -> Vec<u64> {
        self.payloads.iter().map(|payload| payload.size).collect()
    }

    fn read_payload(
        &self,
        payload: usize,
        progress: &mut dyn FnMut(u64) -> Result<()>,
        visit: &mut dyn FnMut(Entry<'_>, &mut dyn Contents) -> Result<()>,
    ) -> Result<()> {
        let Payload { index, stored, .. } = &self.payloads[payload];
        contain(|| match stored {
            Some(source) => payload::read(Cursor::new(Arc::clone(source)), progress, visit),
            // Copying the archive does not copy the list of its files.
            None => payload::read(
                self.zip.clone().by_index(*index).map_err(zip_error)?,
                progress,
                visit,
            ),
        })
    }
}

fn zip_error(error: ZipError) -> Error {
    match error {
        ZipError::Io(error) => Error::reading(PART)(error),
        error => Error::damaged(PART, error.to_string()),
    }
}

fn open_zip(source: &Source) -> Result<Zip> {
    /// The end of a zip file, and the longest comment that can follow it.
    const END: usize = 22 + 0xffff;
    // Without this the crate would look for the end in all of the file.
    let mut end = vec![0; usize::try_from(source.size()).unwrap_or(END).min(END)];
    source
        .read_exact_at(source.size() - end.len() as u64, &mut end)
        .map_err(Error::reading(PART))?;
    if !end.windows(4).any(|bytes| bytes == b"PK\x05\x06") {
        return Err(Error::damaged(
            PART,
            "it has no end, so the file may not be complete",
        ));
    }
    ZipArchive::new(Cursor::new(Arc::clone(source))).map_err(zip_error)
}

/// The HFS+ volumes of a disk or of a disk image.
fn volumes(source: &Source) -> Result<Vec<Source>> {
    let disk = disk_image::open(source)?;
    partitions::hfs_volumes(disk.as_ref().unwrap_or(source))
}

/// The disk image in the installer app on a volume, if there is one.
fn shared_support(volume: &Source) -> Result<Option<Source>> {
    let volume = Volume::open(volume)?;
    for app in volume.list("")? {
        if !(app.folder && app.name.starts_with("Install ") && app.name.ends_with(".app")) {
            continue;
        }
        let mut path = app.name;
        for (name, folder) in [
            ("Contents", true),
            ("SharedSupport", true),
            ("SharedSupport.dmg", false),
        ] {
            if !volume
                .list(&path)?
                .iter()
                .any(|item| item.name == name && item.folder == folder)
            {
                break;
            }
            path = format!("{path}/{name}");
            if !folder {
                return volume.open_file(&path).map(Some);
            }
        }
    }
    Ok(None)
}

/// The zip files on a volume that can be the update.
fn updates(volume: &Source) -> Result<Vec<Source>> {
    let volume = Volume::open(volume)?;
    if !volume
        .list("")?
        .iter()
        .any(|item| item.folder && item.name == UPDATE_FOLDER)
    {
        return Ok(Vec::new());
    }
    let files = volume.list(UPDATE_FOLDER)?;
    let zips = files
        .iter()
        .filter(|item| !item.folder && item.name.ends_with(".zip"));
    zips.map(|zip| volume.open_file(&format!("{UPDATE_FOLDER}/{}", zip.name)))
        .collect()
}

/// What the update says it is.
fn version(zip: &mut Zip) -> Result<MacOsVersion> {
    let info = zip.by_name("Info.plist").map_err(zip_error)?;
    let mut xml = Vec::new();
    info.take(MAX_INFO)
        .read_to_end(&mut xml)
        .map_err(Error::reading(PART))?;
    let info = Value::from_reader_xml(&*xml)
        .map_err(|error| Error::damaged(PART, format!("its Info.plist: {error}")))?;
    let properties = info
        .as_dictionary()
        .and_then(|info| info.get("MobileAssetProperties")?.as_dictionary());
    let text = |key| Some(properties?.get(key)?.as_string()?.to_owned().into());
    text("OSVersion")
        .zip(text("Build"))
        .map(|(version, build)| MacOsVersion { version, build })
        .ok_or_else(|| Error::damaged(PART, "its Info.plist does not say which macOS it is"))
}
