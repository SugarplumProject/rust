//! The definitions, read by `skylight-idl` from the folder of the `skylight-protocol` repository, and the bytes of the recorded
//! messages in them.

use skylight_idl::definitions::{Bytes, Vector, Way};
use skylight_idl::folder::{self, Loaded, Problem};
use skylight_idl::layout::{Layouts, Message};
use skylight_idl::words::PortName;
use sugarplum_models::{MessageId, PortHandle, PortKind, ReturnCode};
use sugarplum_skylight_protocol::message::{Bits, encode_request};

/// The definitions that `SUGARPLUM_HARNESS_MIG_DEFINITIONS` names.
///
/// # Panics
///
/// Panics, which fails the test, if the variable is not set or its folder has not all definitions.
pub fn load() -> Loaded {
    const HOW: &str = "Run the tests in the development shell of the rust repository, which sets it \
        (`nix develop -c cargo test …`), or set it to the absolute path of the folder `definitions` in the \
        skylight-protocol repository.";
    let variable = sugarplum_env::harness::MIG_DEFINITIONS;
    let Some(path) = sugarplum_env::harness::mig_definitions() else {
        panic!("{variable} is not set, and names the definitions to compare with. {HOW}");
    };
    folder::load(&path, None).unwrap_or_else(|problems| {
        let shown = path.display();
        let first = problems.first().map(Problem::to_string).unwrap_or_default();
        panic!(
            "{variable}: can't read the definitions in {shown}: {} problems, first {first}. {HOW}",
            problems.len()
        )
    })
}

/// One routine.
pub struct Routine<'a> {
    /// Apple's name.
    pub name: &'a str,
    /// The request's message id.
    pub id: MessageId,
    /// The kinds of ports that it is served on.
    pub ports: Vec<PortKind>,
    /// The layout of the request.
    pub request: Message<'a>,
    /// The layout of the reply, unless the routine is one-way: Apple's clients ask for none.
    pub reply: Option<Message<'a>>,
    /// The recorded messages.
    pub vectors: Vec<Recorded<'a>>,
}

/// All routines.
///
/// # Panics
///
/// Panics if one has no layout, which `skylight-idl check` reports.
pub fn routines<'a>(layouts: &Layouts<'a>) -> Vec<Routine<'a>> {
    let definitions = layouts.definitions;
    let all = definitions.routines.iter().map(|(name, document)| {
        let routine = &document.content.routine;
        let message = |way| {
            let message = layouts.message(routine, way);
            message.unwrap_or_else(|error| panic!("the {way} of {name} has no layout: {error}"))
        };
        let ports = routine.ports.iter().map(|port| match port.value {
            PortName::Service => PortKind::Service,
            PortName::Session => PortKind::Session,
            PortName::Connection => PortKind::Connection,
        });
        let id = i32::try_from(routine.id.value).map(MessageId);
        Routine {
            name,
            id: id.unwrap_or_else(|_| panic!("{name} has the id {}", routine.id.value)),
            ports: ports.collect(),
            request: message(Way::Request).expect("every routine has a request"),
            reply: message(Way::Reply),
            vectors: definitions.vectors_of(name).map(Recorded).collect(),
        }
    });
    all.collect()
}

/// A recorded request, and its reply.
pub struct Recorded<'a>(&'a Vector);

impl Recorded<'_> {
    /// Its name, which no other vector of the routine has.
    pub fn name(&self) -> &str {
        self.0.name.get_ref().as_str()
    }

    /// The status that a refused request got.
    pub fn status(&self) -> Option<ReturnCode> {
        let status = self.0.status?;
        let code = status.0.try_into();
        Some(ReturnCode(code.unwrap_or_else(|_| {
            panic!("{} has the status {status}", self.name())
        })))
    }

    /// Whether the recorder missed the reply.
    pub fn has_no_reply(&self) -> bool {
        self.0.no_reply == Some(true)
    }

    /// The request as the relay forwards it.
    pub fn forwarded_request(&self) -> Result<Vec<u8>, String> {
        self.forwarded(Way::Request).ok_or("it has no request")?
    }

    /// The reply as the server would give it to the relay, if there is one.
    pub fn forwarded_reply(&self) -> Option<Result<Vec<u8>, String>> {
        self.forwarded(Way::Reply)
    }

    fn forwarded(&self, way: Way) -> Option<Result<Vec<u8>, String>> {
        let bytes = self.0.bytes(way)?;
        Some(forwarded(
            bytes,
            self.0.memory(way),
            self.0.cut == Some(true),
        ))
    }
}

/// A recorded message in the form that goes between the relay and the server. That leaves out what the relay and the kernel
/// own: the ports in the header and their dispositions in its bits, the names of ports, which are all 0 in the definitions, and
/// the addresses of out-of-line memory, whose bytes follow the message instead. Where only the first bytes of the memory are
/// known, the rest are 0.
fn forwarded(message: &Bytes, memory: &[Bytes], cut: bool) -> Result<Vec<u8>, String> {
    let mut memory = memory.iter();
    let mut payload = encode_request(
        &message.0,
        |_, _, _| Ok(PortHandle::NULL),
        |index, _, size| {
            let mut bytes = memory.next().map_or_else(Vec::new, |bytes| bytes.0.clone());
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
