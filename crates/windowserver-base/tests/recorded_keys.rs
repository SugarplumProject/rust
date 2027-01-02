//! Replays the key events Big Sur's WindowServer was recorded sending, and compares the character fields.
//!
//! The US layout they were translated with is read from the Mac that runs the test, because it is Apple's. The test has its
//! own `main`: Text Input Sources only works on the main thread.

#[cfg(target_os = "macos")]
fn main() {
    imp::main();
}

#[cfg(not(target_os = "macos"))]
fn main() {
    println!("recorded_keys: nothing to replay with: Apple's US layout is only on macOS");
}

#[cfg(target_os = "macos")]
mod imp {
    use evdev::KeyCode;
    use sugarplum_ipc::Hello;
    use sugarplum_ipc::relay::{FromRelay, ToRelay};
    use sugarplum_keyboard::Key;
    use sugarplum_models::{
        ConnectionId, DesktopSize, DisplayScale, EvdevCode, EventType, FrontOptions, HostTime, Pid,
        PixelSize, PortHandle, PortKind, ProcessSerialNumber, Seq, WindowId,
    };
    use sugarplum_skylight_protocol::connection::event_stream::{
        EventRecord, FieldId, StreamRecord, shapes,
    };
    use sugarplum_skylight_protocol::connection::{GetPortStreamOutofline, SetKeyTranslationTable};
    use sugarplum_skylight_protocol::handshake::NewConnectionPort;
    use sugarplum_skylight_protocol::message::Message;
    use sugarplum_skylight_protocol::routine::RequestMessage;
    use sugarplum_skylight_protocol::session::SessionUser;
    use sugarplum_skylight_protocol::session::{
        AuditSessionId, CreateApplication, ProcessNotificationMask, SetFrontProcess,
    };
    use sugarplum_sys::hitoolbox::InputSource;
    use sugarplum_windowserver_base::{
        Backings, Config, Input, Peer, ToClient, WindowKey, WindowServer,
    };

    const RECORDED: &str =
        include_str!("../../skylight-protocol/connection/src/recorded/event-streams-paired-3.txt");
    const US: &str = "com.apple.keylayout.US";

    /// The bytes of the Mac's US layout.
    fn us_layout() -> Vec<u8> {
        InputSource::installed()
            .unwrap()
            .into_iter()
            .filter(|source| source.id().unwrap().as_deref() == Some(US))
            .find_map(|source| source.layout().unwrap())
            .unwrap()
            .to_bytes()
    }

    /// The key events that Big Sur's WindowServer was recorded sending. They were translated with the US layout.
    fn recorded_key_events() -> Vec<EventRecord> {
        let bytes = |line: &str| -> Vec<u8> {
            (0..line.len() / 2)
                .map(|at| u8::from_str_radix(&line[at * 2..at * 2 + 2], 16).unwrap())
                .collect()
        };
        RECORDED
            .lines()
            .filter(|line| !line.starts_with('#'))
            .flat_map(|line| events(&bytes(line)))
            .filter(|event| {
                matches!(
                    event.event_type(),
                    Some(EventType::KEY_DOWN | EventType::KEY_UP)
                )
            })
            .collect()
    }

    fn events(stream: &[u8]) -> Vec<EventRecord> {
        let records = shapes::decode_stream(stream);
        records
            .iter()
            .filter_map(StreamRecord::as_event)
            .cloned()
            .collect()
    }

    struct NoPixels;

    impl Backings for NoPixels {
        fn make_buffer(
            &mut self,
            _: sugarplum_models::BufferId,
            _: usize,
        ) -> std::io::Result<std::os::fd::OwnedFd> {
            Err(std::io::ErrorKind::Unsupported.into())
        }
        fn drop_buffer(&mut self, _: sugarplum_models::BufferId) {}
        fn copy_rows(
            &mut self,
            _: WindowKey,
            _: sugarplum_models::PixelSize,
            _: sugarplum_models::BufferId,
            _: sugarplum_models::Rows,
        ) {
        }
        fn forget(&mut self, _: WindowKey) {}
        fn store(&mut self, _: WindowKey, _: PixelSize, _: u32, _: &[u8]) {}
        fn pixels(&self, _: WindowKey) -> Option<&[u8]> {
            None
        }
    }

    /// A server whose front app is a client.
    struct Session {
        server: WindowServer<NoPixels>,
        client: ConnectionId,
    }

    impl Session {
        const PID: Pid = Pid(980);

        fn new(layout: Vec<u8>) -> Self {
            let mut server = WindowServer::new(
                Config {
                    desktop: DesktopSize::new(1280, 800),
                    scale: DisplayScale::new(1),
                    hotkeys: false,
                },
                SessionUser::default(),
                NoPixels,
            );
            let client = server.connect(Peer::Relay(Pid(800))).unwrap();
            let _ = server.handle(client, Hello::Relay);
            let mut session = Self { server, client };
            let process = ProcessSerialNumber { high: 0, low: 9 };
            session.ask(
                PortKind::Session,
                &NewConnectionPort {
                    event_port: PortHandle(3),
                    bundle: "com.apple.calculator".into(),
                    unknown_56: 0,
                    unknown_60: 0,
                    unknown_64: 1,
                },
            );
            session.ask(
                PortKind::Connection,
                &CreateApplication {
                    process,
                    pid: Self::PID,
                    name: "Calculator".into(),
                    session: AuditSessionId(0),
                    unknown_44: 0,
                    unknown_48: 0,
                    for_other: false,
                    connection: ConnectionId(0),
                    notifications: ProcessNotificationMask::empty(),
                },
            );
            session.ask(
                PortKind::Connection,
                &SetFrontProcess {
                    process,
                    options: FrontOptions::empty(),
                    window: WindowId::NONE,
                },
            );
            session.ask(PortKind::Connection, &SetKeyTranslationTable { layout });
            session.fetch();
            session
        }

        fn ask(&mut self, port: PortKind, request: &impl RequestMessage) -> Vec<Vec<u8>> {
            let payload = request.encode();
            let message = FromRelay::Request {
                pid: Self::PID,
                token: Some(Seq(1)),
                port,
                msgh_id: Message::parse(&payload).unwrap().header.id,
                payload,
            };
            let fx = self.server.handle(self.client, message);
            fx.deliveries
                .into_iter()
                .filter_map(|delivery| match delivery.message {
                    ToClient::Relay(ToRelay::Reply { payload, .. }) => Some(payload),
                    _ => None,
                })
                .collect()
        }

        fn fetch(&mut self) -> Vec<EventRecord> {
            let replies = self.ask(PortKind::Connection, &GetPortStreamOutofline);
            let message = Message::parse(&replies[0]).unwrap();
            events(message.region(0).unwrap_or(&[]))
        }

        fn key(&mut self, code: EvdevCode, down: bool) {
            let input = Input::Key {
                code: code.xkb(),
                down,
            };
            let _ = self.server.input(input, HostTime::default());
        }
    }

    fn the_us_layout_gives_the_recorded_character_fields(us: Vec<u8>) {
        const CHARACTER_FIELDS: [FieldId; 7] = [
            FieldId::IS_TRANSLATED,
            FieldId::CHARACTER,
            FieldId::PLAIN_CHARACTER,
            FieldId::UNKNOWN_79,
            FieldId::KEY_FLAGS,
            FieldId::DEAD_KEY_STATE,
            FieldId::KEY_TEXT,
        ];
        let recorded = recorded_key_events();
        assert_eq!(recorded.len(), 72);
        let mut session = Session::new(us);
        for theirs in &recorded {
            let virtual_code = theirs.get_int(FieldId::KEY_CODE).unwrap();
            let code = (0..256)
                .map(EvdevCode)
                .find(|&code| {
                    Key::from_evdev(code).is_some_and(|key| u32::from(key.code.0) == virtual_code)
                })
                .unwrap();
            let modifier = match theirs.get_int(FieldId::MODIFIERS).unwrap() {
                0 => None,
                0x2_0000 => Some(EvdevCode::from_key(KeyCode::KEY_LEFTSHIFT)),
                0x10_0000 => Some(EvdevCode::from_key(KeyCode::KEY_LEFTMETA)),
                flags => panic!("{flags:#x}"),
            };
            for (code, down) in [
                (modifier, true),
                (Some(code), true),
                (Some(code), false),
                (modifier, false),
            ] {
                if let Some(code) = code {
                    session.key(code, down);
                }
            }
            let ours = session.fetch();
            let ours = ours
                .iter()
                .find(|event| event.event_type() == theirs.event_type())
                .unwrap();
            for id in CHARACTER_FIELDS {
                assert_eq!(
                    ours.get(id),
                    theirs.get(id),
                    "field {id} of key {virtual_code}: {theirs:?}"
                );
            }
        }
        println!(
            "{} recorded key events: the same character fields",
            recorded.len()
        );
    }

    pub(super) fn main() {
        the_us_layout_gives_the_recorded_character_fields(us_layout());
    }
}
