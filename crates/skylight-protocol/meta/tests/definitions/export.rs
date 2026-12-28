//! The definitions, as `tools/protospec.py export` of the `skylight-protocol` repository writes them, and the bytes of the
//! recorded messages in them.

use std::collections::BTreeMap;

use serde::Deserialize;
use sugarplum_models::{MessageId, PortHandle, PortKind, ReturnCode};
use sugarplum_skylight_protocol::message::{Bits, encode_request};

/// The version of the export that these types read.
const FORMAT: u32 = 7;

/// All definitions.
#[derive(Deserialize)]
pub struct Export {
    format: u32,
    /// The types of fields, by name.
    pub types: BTreeMap<String, Type>,
    /// The routines, by Apple's name.
    pub routines: BTreeMap<String, Routine>,
}

/// A type that a field can name.
#[derive(Deserialize)]
pub struct Type {
    /// What it is on the wire, such as `u32` or `u8[16]`. A structure has `fields` instead.
    pub wire: Option<String>,
    /// The fields of a structure.
    #[serde(default)]
    pub fields: Vec<Member>,
}

/// A field of a structure.
#[derive(Deserialize)]
pub struct Member {
    /// Its name.
    pub name: String,
    /// Its type, or a number.
    #[serde(rename = "type")]
    pub kind: String,
    /// How many there are.
    #[serde(default = "one")]
    pub times: usize,
}

/// One routine.
#[derive(Deserialize)]
pub struct Routine {
    /// The request's message id.
    pub id: MessageId,
    /// The kinds of ports that it is served on.
    #[serde(deserialize_with = "port_kinds")]
    pub ports: Vec<PortKind>,
    /// Whether Apple's clients ask for no reply.
    pub one_way: bool,
    /// The request.
    pub request: Message,
    /// The reply, unless the routine is one-way.
    pub reply: Option<Message>,
    /// The recorded messages.
    pub vectors: Vec<Vector>,
}

/// The layout of a message.
#[derive(Deserialize)]
pub struct Message {
    /// Its size.
    pub size: Size,
    /// Its fields, without the status.
    pub fields: Vec<Field>,
}

/// The size of a message in bytes, without its out-of-line memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Size {
    /// Always the same.
    Fixed(usize),
    /// The least and the most.
    Between(usize, usize),
}

/// A field of a message.
#[derive(Deserialize)]
pub struct Field {
    /// Its name.
    pub name: String,
    /// Its offset, if the fields in `after` are empty.
    pub at: usize,
    /// The fields of variable length before it.
    #[serde(default)]
    pub after: Vec<After>,
    /// Its type, a number, or what memory or a port holds.
    #[serde(rename = "type")]
    pub kind: String,
    /// Where it is, if not in the body.
    #[serde(rename = "in")]
    pub place: Option<Place>,
    /// The right that a port has.
    pub right: Option<String>,
    /// What it is on the wire, if it is in the body: numbers, `text` or `bytes`.
    pub wire: Option<String>,
    /// Whether it is an array.
    #[serde(default)]
    pub list: bool,
    /// How many there are.
    #[serde(default = "one")]
    pub times: usize,
    /// The field whose size in bytes it is.
    pub size_of: Option<String>,
    /// The text whose length it is.
    pub length_of: Option<String>,
    /// The array whose number of items it is.
    pub count_of: Option<String>,
    /// The most that a count can be.
    pub max: Option<usize>,
}

/// How a field of variable length moves the ones behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub struct After {
    /// How many bytes each unit of its count adds.
    pub each: usize,
    /// Whether they are padded to a word.
    pub padded: bool,
}

/// Where a field is that is not in the body.
#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    /// Out-of-line memory.
    Memory,
    /// A port descriptor.
    Port,
}

/// A recorded request, and its reply.
#[derive(Deserialize)]
pub struct Vector {
    /// Its name, which no other vector of the routine has.
    pub name: String,
    /// The status that a refused request got.
    pub status: Option<ReturnCode>,
    /// Whether the memory has only its first bytes.
    #[serde(default)]
    pub cut: bool,
    /// Whether the recorder missed the reply.
    #[serde(default)]
    pub no_reply: bool,
    /// The request.
    pub request: Hex,
    /// The request's out-of-line memory.
    #[serde(default)]
    pub request_memory: Vec<Hex>,
    /// The reply.
    pub reply: Option<Hex>,
    /// The reply's out-of-line memory.
    #[serde(default)]
    pub reply_memory: Vec<Hex>,
}

/// Bytes, written in hexadecimal.
#[derive(Clone, Deserialize)]
#[serde(try_from = "String")]
pub struct Hex(pub Vec<u8>);

impl TryFrom<String> for Hex {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        let digit = |byte: &u8| char::from(*byte).to_digit(16).map(|digit| digit as u8);
        let (pairs, rest) = text.as_bytes().as_chunks::<2>();
        pairs
            .iter()
            .map(|[high, low]| Some(digit(high)? << 4 | digit(low)?))
            .collect::<Option<_>>()
            .filter(|_| rest.is_empty())
            .map(Self)
            .ok_or_else(|| format!("{text:?} is not hexadecimal"))
    }
}

const fn one() -> usize {
    1
}

fn port_kinds<'de, D: serde::Deserializer<'de>>(source: D) -> Result<Vec<PortKind>, D::Error> {
    Vec::<String>::deserialize(source)?
        .iter()
        .map(|name| match name.as_str() {
            "service" => Ok(PortKind::Service),
            "session" => Ok(PortKind::Session),
            "connection" => Ok(PortKind::Connection),
            other => Err(serde::de::Error::custom(format!("no port kind {other:?}"))),
        })
        .collect()
}

impl Export {
    /// The definitions that `SUGARPLUM_HARNESS_MIG_DEFINITIONS` names.
    ///
    /// # Panics
    ///
    /// Panics, which fails the test, if the variable is not set or does not name an export that these types can read.
    pub fn load() -> Self {
        const HOW: &str = "Run the tests in the development shell of the rust repository, which sets it \
            (`nix develop -c cargo test …`), or set it to the absolute path of an export: `just export > FILE` in \
            the skylight-protocol repository.";
        let variable = sugarplum_env::harness::MIG_DEFINITIONS;
        let Some(path) = sugarplum_env::harness::mig_definitions() else {
            panic!("{variable} is not set, and names the definitions to compare with. {HOW}");
        };
        let shown = path.display();
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("{variable}: can't read {shown}: {error}. {HOW}"));
        let export: Self = serde_json::from_str(&text).unwrap_or_else(|error| {
            panic!("{variable}: {shown} is not an export of format {FORMAT}: {error}. {HOW}")
        });
        assert_eq!(
            export.format, FORMAT,
            "{variable}: {shown} has another format than these tests read: change tests/definitions/export.rs"
        );
        export
    }
}

impl Vector {
    /// The request as the relay forwards it.
    pub fn forwarded_request(&self) -> Result<Vec<u8>, String> {
        forwarded(&self.request, &self.request_memory, self.cut)
    }

    /// The reply as the server would give it to the relay, if there is one.
    pub fn forwarded_reply(&self) -> Option<Result<Vec<u8>, String>> {
        Some(forwarded(
            self.reply.as_ref()?,
            &self.reply_memory,
            self.cut,
        ))
    }
}

/// A recorded message in the form that goes between the relay and the server. That leaves out what the relay and the kernel
/// own: the ports in the header and their dispositions in its bits, the names of ports, which are all 0 in the definitions, and
/// the addresses of out-of-line memory, whose bytes follow the message instead. Where only the first bytes of the memory are
/// known, the rest are 0.
fn forwarded(message: &Hex, memory: &[Hex], cut: bool) -> Result<Vec<u8>, String> {
    let mut memory = memory.iter();
    let mut payload = encode_request(
        &message.0,
        |_, _, _| Ok(PortHandle::NULL),
        |index, _, size| {
            let mut bytes = memory.next().map_or_else(Vec::new, |hex| hex.0.clone());
            let size = size as usize;
            if cut && bytes.len() < size {
                bytes.resize(size, 0);
            }
            if bytes.len() == size {
                Ok(bytes)
            } else {
                let held = bytes.len();
                Err(format!(
                    "descriptor {index} has {size} bytes and its memory {held}"
                ))
            }
        },
    )
    .map_err(|error| error.to_string())?;
    let bits = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
    payload[..4].copy_from_slice(&(bits & Bits::COMPLEX.bits()).to_le_bytes());
    Ok(payload)
}

/// A forwarded message with the names of its ports left out, as they are in the definitions. The server names a port that the
/// relay owns, such as the session's, with a handle.
pub fn without_port_names(payload: &[u8]) -> Vec<u8> {
    let size = u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]) as usize;
    let blob = &payload[size..];
    encode_request(
        payload,
        |_, _, _| Ok::<_, String>(PortHandle::NULL),
        |_, offset, size| Ok(blob[offset as usize..][..size as usize].to_vec()),
    )
    .unwrap_or_else(|error| panic!("our own reply can't be read: {error}"))
}
