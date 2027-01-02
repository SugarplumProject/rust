//! What Sugarplum takes from Big Sur 11.7.11, the last version of macOS 11.
//!
//! Each hash and signature is of the files that `ipsw` unpacked from the same installer.

use std::borrow::Cow;

use uuid::uuid;

use super::{Layout, MacOsVersion, Pin, Release, Rule, Tree};
use crate::tree::{Hash, TreeSignature};

/// Big Sur 11.7.11 (20G1443), in the folders that `runtime/paths.sh` lists for `SUGARPLUM_RUNTIME_APPLE`, and `extras`.
pub const BIG_SUR: Release<'static> = Release {
    version: MacOsVersion {
        version: Cow::Borrowed("11.7.11"),
        build: Cow::Borrowed("20G1443"),
    },
    trees: &[DYLD, DAEMONS, UI, OPENCL, CORE, FINDER_ICONS, APPS, EXTRAS],
};

const fn hash(text: &str) -> Hash {
    Hash::from_hex(text).expect("a hash is 64 hexadecimal digits")
}

const fn signature(text: &str) -> TreeSignature {
    TreeSignature(hash(text))
}

const fn resources(framework: &'static str, version: &'static str) -> Rule<'static> {
    Rule::Resources { framework, version }
}

/// The code of Apple's frameworks, for Intel.
const DYLD: Tree<'_> = Tree {
    name: "dyld",
    extra: false,
    signature_file: false,
    layout: Layout::Flat,
    rules: &[Rule::Item("System/Library/dyld/dyld_shared_cache_x86_64")],
    pins: &[Pin::SharedCache {
        path: "dyld_shared_cache_x86_64",
        size: 2_449_473_536,
        uuid: uuid!("189a6052-c484-3fd5-80ef-60e6747735c8"),
        hash: hash("4e678bfeaefcb3a2443e737a04362c394a9989cc03d3b1c319b2b568b3a15fab"),
    }],
};

/// The daemons that we run, with their jobs and sandbox profiles.
const DAEMONS: Tree<'_> = Tree {
    name: "daemons",
    extra: false,
    signature_file: false,
    layout: Layout::Flat,
    rules: &[
        Rule::Item("System/Library/CoreServices/launchservicesd"),
        Rule::Item("usr/libexec/lsd"),
        Rule::Item("System/Library/LaunchDaemons/com.apple.lsd.plist"),
        Rule::Item("usr/sbin/filecoordinationd"),
        Rule::Item("System/Library/LaunchDaemons/com.apple.FileCoordination.plist"),
        Rule::Item("System/Library/CoreServices/appleeventsd"),
        Rule::Item("System/Library/LaunchDaemons/com.apple.coreservices.appleevents.plist"),
        Rule::Item("System/Library/CoreServices/iconservicesd"),
        Rule::Item("System/Library/LaunchDaemons/com.apple.iconservices.iconservicesd.plist"),
        Rule::Item("System/Library/CoreServices/iconservicesagent"),
        // LaunchDaemons has a second job with this name, which runs the agent as root.
        Rule::Item("System/Library/LaunchAgents/com.apple.iconservices.iconservicesagent.plist"),
        // The daemons themselves are in UI, with the rest of their folder.
        Rule::Item("System/Library/LaunchAgents/com.apple.fontd.useragent.plist"),
        Rule::Item("System/Library/LaunchAgents/com.apple.FontWorker.plist"),
        // What compiles the programs of OpenCL. The folders 3425AMD and 3600 have others, with an LLVM of their own.
        Rule::Item("System/Library/Frameworks/OpenGL.framework/Versions/A/Libraries/CVMServer"),
        Rule::Item("System/Library/Frameworks/OpenGL.framework/Versions/A/Libraries/CVMCompiler"),
        Rule::Item("System/Library/LaunchDaemons/com.apple.cvmsServ.plist"),
        Rule::Item("System/Library/LaunchAgents/com.apple.cvmsCompAgent_x86_64.plist"),
        Rule::Item("System/Library/LaunchAgents/com.apple.cvmsCompAgent_x86_64_1.plist"),
        Rule::Item("System/Library/Sandbox/Profiles/system.sb"),
        Rule::Item("System/Library/Sandbox/Profiles/com.apple.iconservicesd.sb"),
        Rule::Item("System/Library/Sandbox/Profiles/com.apple.iconservicesagent.sb"),
    ],
    pins: &[
        Pin::File(
            "launchservicesd",
            hash("74d433a71cd9a880d164b1dd349dec6b26719fc8af5b156cf65ba77983b9893b"),
        ),
        Pin::File(
            "lsd",
            hash("6714f4f9b1b240cea324fa39a1fd240bdc0d0220153c26c53ba0f8f6c01a51a2"),
        ),
        Pin::File(
            "com.apple.lsd.plist",
            hash("a9779e04732fbac009774b1fd9ce005ddc5d11e155dcdd94091fe2033c830b7c"),
        ),
        Pin::File(
            "filecoordinationd",
            hash("8b8eaf7400018d303cec3a57522d4e89d8f54627f69e816ea6ea66e14b9d67f0"),
        ),
        Pin::File(
            "com.apple.FileCoordination.plist",
            hash("c95e9f6824ab394bc9fd438cdd530a0c8cb68444367aa8059bcff36919defa14"),
        ),
        Pin::File(
            "appleeventsd",
            hash("dc06619de6ccb542009d8c5caa670fc0a3c1b52cc3f7e6e96548819737196e20"),
        ),
        Pin::File(
            "com.apple.coreservices.appleevents.plist",
            hash("6e0226cca649935a88d00a87158407b172b2922d2c419dc3b8cba75228599316"),
        ),
        Pin::File(
            "iconservicesd",
            hash("7375e27b6947e814546fa1aa88ac9c847acdecd6fe2081739f6112db4cdbeb08"),
        ),
        Pin::File(
            "com.apple.iconservices.iconservicesd.plist",
            hash("698319303dc0e031f05dfc0055bd69dc3c7f84d9ad1a1fd5fb3ddf577cda177e"),
        ),
        Pin::File(
            "iconservicesagent",
            hash("3eaeb6bbead913ff13caef5dc6c8ff347000b2b22b5fe18ae7ba57198018a66d"),
        ),
        Pin::File(
            "com.apple.iconservices.iconservicesagent.plist",
            hash("d428ea0a01c0ccfd388686f4df4ceb35449d842d3aec37657eaa1c0404fe2d0e"),
        ),
        Pin::File(
            "com.apple.fontd.useragent.plist",
            hash("d100dbe8698f8beb224d400f8f4d4fe8bf509395ccdbb02843d317b406290a6f"),
        ),
        Pin::File(
            "com.apple.FontWorker.plist",
            hash("f0edff5ba7ca93acfcb462d61f1f40e75d92e6caaf8fa99393bc470885066da8"),
        ),
        Pin::File(
            "CVMServer",
            hash("320f364b37084e2af8fc6a3760a6e1179de8b6c6961f8546ba8d9e5a8182ff99"),
        ),
        Pin::File(
            "CVMCompiler",
            hash("73f7e721990266b0591e7eba37c8da95a6f31f502b451a641cfd38b0c994dd71"),
        ),
        Pin::File(
            "com.apple.cvmsServ.plist",
            hash("b4e9090b0614ec248c660c847c2f5c044f89bad7aaad83f24aad966724aa6395"),
        ),
        Pin::File(
            "com.apple.cvmsCompAgent_x86_64.plist",
            hash("d2bf360121fea1e1d1ec86a09c2f8cea99d67c2ce8831403bab69bea913dbb47"),
        ),
        Pin::File(
            "com.apple.cvmsCompAgent_x86_64_1.plist",
            hash("dd717f0a641afa9ee44751c61f28f8269b5df367127976c616789d2f1870928a"),
        ),
        Pin::File(
            "system.sb",
            hash("ad376bbfd11de661800fed586e6d87fb1ea99950ad109ee18eaf1d6c3961d6b8"),
        ),
        Pin::File(
            "com.apple.iconservicesd.sb",
            hash("07e33aa9f5ef10c4b78031c81f7da9bebf814660b176b54ed4fadb3410eec2c9"),
        ),
        Pin::File(
            "com.apple.iconservicesagent.sb",
            hash("bfd0bbbeed6df51433d8310d2891ee3a6de89cfe2d4a18a7969c699cc6cc50fa"),
        ),
    ],
};

const ATS: &str =
    "System/Library/Frameworks/ApplicationServices.framework/Versions/A/Frameworks/ATS.framework";

/// The resources that AppKit and what it needs read from files.
const UI: Tree<'_> = Tree {
    name: "ui",
    extra: false,
    signature_file: true,
    layout: Layout::AsOnMacOs,
    rules: &[
        Rule::Folder("System/Library/CoreServices/SystemAppearance.bundle"),
        Rule::Folder("System/Library/ColorSync/Profiles"),
        Rule::Folder("System/Library/Keyboard Layouts"),
        Rule::Item("usr/share/icu/icudt66l.dat"),
        Rule::Item("System/Library/Fonts/Courier.dfont"),
        Rule::Item("System/Library/Fonts/Geneva.dfont"),
        Rule::Item("System/Library/Fonts/Helvetica.ttc"),
        Rule::Item("System/Library/Fonts/HelveticaNeue.ttc"),
        Rule::Item("System/Library/Fonts/Keyboard.ttf"),
        Rule::Item("System/Library/Fonts/LastResort.otf"),
        Rule::Item("System/Library/Fonts/LucidaGrande.ttc"),
        Rule::Item("System/Library/Fonts/Menlo.ttc"),
        Rule::Item("System/Library/Fonts/Monaco.dfont"),
        Rule::Item("System/Library/Fonts/SFCompact.ttf"),
        Rule::Item("System/Library/Fonts/SFCompactItalic.ttf"),
        Rule::Item("System/Library/Fonts/SFCompactRounded.ttf"),
        Rule::Item("System/Library/Fonts/SFNS.ttf"),
        Rule::Item("System/Library/Fonts/SFNSItalic.ttf"),
        Rule::Item("System/Library/Fonts/SFNSMono.ttf"),
        Rule::Item("System/Library/Fonts/SFNSMonoItalic.ttf"),
        Rule::Item("System/Library/Fonts/SFNSRounded.ttf"),
        Rule::Item("System/Library/Fonts/Symbol.ttf"),
        Rule::Item("System/Library/Fonts/Times.ttc"),
        Rule::Item("System/Library/Fonts/ZapfDingbats.ttf"),
        resources("System/Library/Frameworks/AppKit.framework", "C"),
        resources(
            "System/Library/Frameworks/Carbon.framework/Versions/A/Frameworks/HIToolbox.framework",
            "A",
        ),
        resources("System/Library/Frameworks/CoreFoundation.framework", "A"),
        resources("System/Library/Frameworks/CoreGraphics.framework", "A"),
        resources("System/Library/Frameworks/CoreText.framework", "A"),
        resources("System/Library/Frameworks/Foundation.framework", "C"),
        resources(
            "System/Library/PrivateFrameworks/ChunkingLibrary.framework",
            "A",
        ),
        resources("System/Library/PrivateFrameworks/CoreUI.framework", "A"),
        resources(
            "System/Library/PrivateFrameworks/DesktopServicesPriv.framework",
            "A",
        ),
        resources("System/Library/PrivateFrameworks/FinderKit.framework", "A"),
        resources(
            "System/Library/PrivateFrameworks/GenerationalStorage.framework",
            "A",
        ),
        resources("System/Library/PrivateFrameworks/Sharing.framework", "A"),
        resources(
            "System/Library/PrivateFrameworks/UIFoundation.framework",
            "A",
        ),
        resources(ATS, "A"),
        Rule::Folder(
            "System/Library/Frameworks/ApplicationServices.framework/Versions/A/Frameworks/ATS.framework/Versions/A/Support",
        ),
    ],
    pins: &[Pin::Tree(signature(
        "da986496a86cea57424747c596adec9382c247104484c4550f88833ee81f155f",
    ))],
};

/// What OpenCL and its compiler, `CVMCompiler` in [`DAEMONS`], need beside the cache for the processor: no `openclc`, and nothing for
/// i386, arm64 or a GPU. CoreImage draws with it.
const OPENCL: Tree<'_> = Tree {
    name: "opencl",
    extra: false,
    signature_file: true,
    layout: Layout::AsOnMacOs,
    rules: &[
        Rule::Item("System/Library/Frameworks/OpenCL.framework/Libraries"),
        Rule::Item("System/Library/Frameworks/OpenCL.framework/Resources"),
        Rule::Item("System/Library/Frameworks/OpenCL.framework/Versions/Current"),
        Rule::Files {
            folder: "System/Library/Frameworks/OpenCL.framework/Versions/A/Libraries/ImageFormats",
            ending: ".dylib",
        },
        Rule::Item(
            "System/Library/Frameworks/OpenCL.framework/Versions/A/Libraries/libCLVMCPUPlugin.dylib",
        ),
        Rule::Item(
            "System/Library/Frameworks/OpenCL.framework/Versions/A/Libraries/Vectorizer.dylib",
        ),
        Rule::Item("System/Library/Frameworks/OpenCL.framework/Versions/A/Resources/Info.plist"),
        Rule::Item("System/Library/Frameworks/OpenCL.framework/Versions/A/Resources/version.plist"),
        Rule::Item(
            "System/Library/Frameworks/OpenCL.framework/Versions/A/Resources/cl_kernel.x86_64.pch",
        ),
        Rule::Item(
            "System/Library/Frameworks/OpenCL.framework/Versions/A/Resources/cl_kernel.x86_64.fmath.pch",
        ),
        Rule::Item(
            "System/Library/Frameworks/OpenCL.framework/Versions/A/Resources/runtime.x86_64.bc",
        ),
        Rule::Folder("System/Library/Frameworks/OpenCL.framework/Versions/A/lib"),
        Rule::Item("System/Library/Frameworks/OpenGL.framework/Libraries"),
        Rule::Item("System/Library/Frameworks/OpenGL.framework/Resources"),
        Rule::Item("System/Library/Frameworks/OpenGL.framework/Versions/Current"),
        Rule::Item(
            "System/Library/Frameworks/OpenGL.framework/Versions/A/Resources/cvmsConfig.plist",
        ),
    ],
    pins: &[Pin::Tree(signature(
        "132279bd223a19d61a4d9e2bbc3c1b389510f6fc1fd3d1ea9452e557b933d3f7",
    ))],
};

/// The programs that make up the desktop.
const CORE: Tree<'_> = Tree {
    name: "core",
    extra: false,
    signature_file: true,
    layout: Layout::Below("System/Library/CoreServices"),
    rules: &[
        Rule::Folder("System/Library/CoreServices/Finder.app"),
        Rule::Folder("System/Library/CoreServices/Dock.app"),
    ],
    pins: &[Pin::Tree(signature(
        "5a486d7b26d7efd17e02845a99d3955e50ee7c98ac37d0d9f407b59f3c4e2914",
    ))],
};

/// Icons of files and folders, and the symbols in windows.
const FINDER_ICONS: Tree<'_> = Tree {
    name: "finder-icons",
    extra: false,
    signature_file: true,
    layout: Layout::AsOnMacOs,
    rules: &[
        Rule::Folder("System/Library/CoreServices/CoreTypes.bundle/Contents/Resources"),
        Rule::Item("System/Library/CoreServices/CoreTypes.bundle/Contents/Info.plist"),
        // Nothing reads these two lists of XProtect, but they are part of the signature.
        Rule::Folder(
            "System/Library/Templates/Data/Library/Apple/System/Library/CoreServices/CoreTypes.bundle/Contents/Resources",
        ),
        Rule::Folder("System/Library/CoreServices/CoreGlyphs.bundle"),
        Rule::Folder("System/Library/CoreServices/CoreGlyphsPrivate.bundle"),
        Rule::Folder(
            "System/Library/PrivateFrameworks/IconFoundation.framework/Versions/A/Resources",
        ),
        Rule::Folder(
            "System/Library/PrivateFrameworks/IconServices.framework/Versions/A/Resources",
        ),
    ],
    pins: &[Pin::Tree(signature(
        "28a739d41f016febd8238d9334f19173c66412a2b6b6ea2102ac0316400a668f",
    ))],
};

/// Other apps.
const APPS: Tree<'_> = Tree {
    name: "apps",
    extra: false,
    signature_file: false,
    layout: Layout::Below("System/Applications"),
    rules: &[
        Rule::Folder("System/Applications/Calculator.app"),
        Rule::Folder("System/Applications/TextEdit.app"),
    ],
    pins: &[
        Pin::Folder(
            "Calculator.app",
            signature("35c21477d5161c9c2db1db9dd1c10c56d46bd10fdca9b2e322dd186bb76a3185"),
        ),
        Pin::Folder(
            "TextEdit.app",
            signature("e288e8aa03d68647e1080a25b2b8afe8cc655f817a691a23801f5996c40c13f2"),
        ),
    ],
};

/// What only the test harness uses.
const EXTRAS: Tree<'_> = Tree {
    name: "extras",
    extra: true,
    signature_file: false,
    layout: Layout::AsOnMacOs,
    rules: &[
        Rule::Folder("System/Library/CoreServices/SystemUIServer.app"),
        Rule::Folder("System/Library/CoreServices/ControlCenter.app"),
        Rule::Item(
            "System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/Resources/WindowServer",
        ),
        Rule::Folder("System/Library/CoreServices/Menu Extras/Eject.menu"),
        Rule::Folder("System/Library/CoreServices/Menu Extras/TimeMachine.menu"),
        Rule::Folder("System/Library/CoreServices/Menu Extras/VPN.menu"),
    ],
    pins: &[
        Pin::Folder(
            "System/Library/CoreServices/SystemUIServer.app",
            signature("5ec89494d26765c2cfe9664dd32f8c146d2ceffbe58c7f379d7edfdd9ee121a3"),
        ),
        Pin::Folder(
            "System/Library/CoreServices/ControlCenter.app",
            signature("302496deb7007c78f07f84ec775fc32e64418a1dbfe5cace7e1aca3b2cb6f354"),
        ),
        Pin::File(
            "System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/Resources/WindowServer",
            hash("40ca95239aeae94c499e868a2c5293c8b43f292793aac4911a7f9786254cac4d"),
        ),
        Pin::Folder(
            "System/Library/CoreServices/Menu Extras/Eject.menu",
            signature("3e17eb48a7e0ec7ed5f9986e152b3b3063257546920bdcaa03468aff1de63c55"),
        ),
        Pin::Folder(
            "System/Library/CoreServices/Menu Extras/TimeMachine.menu",
            signature("22c3a2e7e79adeabf407ed70b3cc1750955c44eb16053fcfeef1858e45e44504"),
        ),
        Pin::Folder(
            "System/Library/CoreServices/Menu Extras/VPN.menu",
            signature("b3a38d4c729b6d091bd82a300831f7367cfeb04129c0cf6bcd913d8ce342e059"),
        ),
    ],
};

#[cfg(test)]
mod tests {
    use super::*;

    const STORAGE: &str = "System/Library/PrivateFrameworks/GenerationalStorage.framework";
    const CL: &str = "System/Library/Frameworks/OpenCL.framework";
    const GL: &str = "System/Library/Frameworks/OpenGL.framework";

    /// The tree and the place in it of a path below a framework.
    fn place(framework: &str, path: &str) -> Option<(&'static str, String)> {
        let path = format!("{framework}/{path}");
        let wanted = BIG_SUR.wanted(true);
        let mut matching = wanted.iter().filter(|wanted| wanted.matches(&path));
        let found = matching.next()?;
        assert!(matching.next().is_none(), "{path} matches twice");
        Some((found.tree_name, found.place(&path).unwrap().to_owned()))
    }

    #[test]
    fn only_what_is_needed_of_a_framework_is_taken() {
        for (tree, framework, paths) in [
            (
                "ui",
                STORAGE,
                &[
                    "Resources",
                    "Versions/Current",
                    "Versions/A/Resources/Info.plist",
                ][..],
            ),
            (
                "opencl",
                CL,
                &[
                    "Libraries",
                    "Resources",
                    "Versions/Current",
                    "Versions/A/Libraries/ImageFormats/float_i.dylib",
                    "Versions/A/Libraries/ImageFormats/unorm8_bgra.dylib",
                    "Versions/A/Libraries/libCLVMCPUPlugin.dylib",
                    "Versions/A/Libraries/Vectorizer.dylib",
                    "Versions/A/Resources/Info.plist",
                    "Versions/A/Resources/version.plist",
                    "Versions/A/Resources/cl_kernel.x86_64.pch",
                    "Versions/A/Resources/cl_kernel.x86_64.fmath.pch",
                    "Versions/A/Resources/runtime.x86_64.bc",
                    "Versions/A/lib/clang/3.2/include/cl_kernel.h",
                    "Versions/A/lib/clang/3.2/include/cl_kernel_shared.h",
                ],
            ),
            (
                "opencl",
                GL,
                &[
                    "Libraries",
                    "Resources",
                    "Versions/Current",
                    "Versions/A/Resources/cvmsConfig.plist",
                ],
            ),
        ] {
            for path in paths {
                assert_eq!(
                    place(framework, path),
                    Some((tree, format!("{framework}/{path}")))
                );
            }
        }
        for (framework, paths) in [
            // The daemon in Support does not run.
            (
                STORAGE,
                &[
                    "Versions/A/Support/revisiond",
                    "Versions/A/_CodeSignature/CodeResources",
                ][..],
            ),
            // What compiles for another processor or for a GPU, and what is in the shared cache.
            (
                CL,
                &[
                    "Versions/A/Libraries/openclc",
                    "Versions/A/Libraries/AMDil.dylib",
                    "Versions/A/Libraries/libCLVMAMDilPlugin.dylib",
                    "Versions/A/Libraries/libCLVMIGCPlugin.dylib",
                    "Versions/A/Libraries/NVPTX.dylib",
                    "Versions/A/Resources/cl_kernel.i386.pch",
                    "Versions/A/Resources/cl_kernel.amd64.pch",
                    "Versions/A/Resources/runtime.arm64.bc",
                    "Versions/A/Resources/runtime.igil64.bc",
                    "Versions/A/Resources/BridgeSupport/OpenCL.bridgesupport",
                    "Versions/A/OpenCL",
                    "Versions/A/_CodeSignature/CodeResources",
                ],
            ),
            (
                GL,
                &[
                    "Versions/A/Libraries/3600/CVMCompiler",
                    "Versions/A/Libraries/3425AMD/CVMCompiler",
                    "Versions/A/Resources/Info.plist",
                ],
            ),
            (
                "Other/System/Library/Frameworks/OpenCL.framework",
                &["Libraries"],
            ),
        ] {
            for path in paths {
                assert_eq!(place(framework, path), None, "{framework}/{path}");
            }
        }
    }

    #[test]
    fn the_daemons_are_in_one_folder() {
        for name in ["CVMServer", "CVMCompiler"] {
            assert_eq!(
                place(GL, &format!("Versions/A/Libraries/{name}")),
                Some(("daemons", name.to_owned()))
            );
        }
    }
}
