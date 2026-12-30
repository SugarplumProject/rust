//! The macros that declare messages: `request!` for one routine's request, `reply!` for its reply, `structure!` for a structure in
//! them, `calls!` for the enums of a group's requests and of their replies, and `wire!` for the types of fields that only wrap a number or a
//! set of flags.
//!
//! # `request!`
//!
//! The type of a request and its [`RequestMessage`](crate::routine::RequestMessage).
//!
//! ```text
//! request! {
//!     /// `GetKeyFocusProcess` (29339): which process has the keyboard.
//!     ///
//!     /// - **Reply:** [`GetKeyFocusProcessReply`](super::GetKeyFocusProcessReply).
//!     /// - **Samples:** 45.
//!     GetKeyFocusProcess = 29339 -> GetKeyFocusProcessReply
//! }
//! request! {
//!     /// `SetWindowProperty` (29248): ...
//!     SetWindowProperty = 29248 -> () {
//!         /// The window.
//!         window: WindowId,
//!         /// The key.
//!         key: Text as InlineText<0x80>,
//!         /// The value.
//!         value: PropertyValue as OutOfLine,
//!     }
//! }
//! request! {
//!     /// `PlaceTap` (29828): ...
//!     PlaceTap = 29828 -> PlaceTapReply
//!     ports {
//!         /// The port that the events go to.
//!         port: MoveSend,
//!     }
//!     body {
//!         /// Where the tap goes.
//!         location: EventTapLocation,
//!         // ...
//!     }
//! }
//! ```
//!
//! - The name and the number are the type's and the request's message id.
//! - The type after the arrow is what the routine sends back when it was carried out, its
//!   [`Reply`](crate::routine::RequestMessage::Reply): `()` for a status alone, `bool` for a status and a boolean, the
//!   routine's own type for any other reply, or [`NoReply`](crate::replies::NoReply).
//! - Without braces the request is a bare header, and the type a unit struct.
//! - The fields are in the order of the wire, which is what the message is read and written by. Out-of-line regions are in the
//!   order of their descriptors, and each is a field where its count is in the body.
//! - `as` names the [`Codec`](crate::body::Codec) that reads and writes a field. Without it the field is
//!   [`Plain`](crate::body::Plain): a type that is a fixed number of words.
//! - `ports` are fields that hold a [`PortHandle`](sugarplum_models::PortHandle), in the order of their descriptors. The
//!   other fields are then in a `body`. The only [`Disposition`](crate::message::Disposition) to name is `MoveSend`, because
//!   the stubs refuse any other. Such a request has no out-of-line regions, which is checked when this compiles, and its
//!   reply is `()` or a plain name.
//! - The documentation and attributes go to the type or field they are on. `docs/RUST_STYLE.md` sets the shape of a message's
//!   documentation, and `scripts/check-mig-docs.py` checks it. A type with fields is `Clone`, `Debug` and
//!   `PartialEq`, and takes the traits that only some requests can have from a `#[derive(Copy, Eq)]` of its own. A bare
//!   request is `Copy` and `Eq` too.
//!
//! The decoder follows the rules in [`crate::body`]: the descriptors are checked first, then the fields are read, and the
//! message must end where they do.
//!
//! The codecs also give the request's [`LAYOUT`](crate::routine::RequestMessage::LAYOUT), which the tests compare with the
//! definitions of the messages.
//!
//! ## A type of our own
//!
//! A request that means more than its fields say one by one has a type that is written by hand, and is converted:
//!
//! ```text
//! request! {
//!     /// What a [`FlushRegion`] has on the wire.
//!     FlushRegion through FlushRegionWire = 29281 -> NoReply {
//!         /// The window.
//!         window: WindowId,
//!         /// The region.
//!         region: Vec<u8> as OutOfLine,
//!     }
//! }
//! ```
//!
//! This declares `FlushRegionWire`, with exactly the fields of the message and only for the crate, and the `RequestMessage` of
//! `FlushRegion` through it. By hand are the type, a `TryFrom<FlushRegionWire>` whose `Error` is a
//! [`MigError`](crate::message::MigError), also if it refuses nothing, and a `From<&FlushRegion>` for the way back. The
//! conversion comes after all checks of the message, so its errors do too.
//!
//! # `reply!`
//!
//! The type of a reply and its [`ReplyMessage`](crate::routine::ReplyMessage).
//!
//! ```text
//! reply! {
//!     /// The reply to [`CreateWindow`](super::CreateWindow): the new window and a memory entry with its state.
//!     ///
//!     /// - **Layout:** 68 bytes, complex: ...
//!     CreateWindowReply for CreateWindow, 68 bytes
//!     ports {
//!         /// The memory entry.
//!         state: MoveSend,
//!     }
//!     body {
//!         /// The new window.
//!         window: WindowId,
//!         // ...
//!     }
//! }
//! reply! {
//!     /// The reply to `GetDebugOptions`: ...
//!     GetDebugOptionsReply for GetDebugOptions, 40 bytes
//!     status body {
//!         /// The option bits.
//!         options: u32,
//!     }
//! }
//! reply! {
//!     /// The reply to `SpaceCopyName`: ...
//!     #[derive(Eq)]
//!     SpaceCopyNameReply for SpaceCopyName, 44 to 1068 bytes
//!     status body {
//!         /// The name.
//!         name: Text as InlineText<0x400>,
//!     }
//! }
//! ```
//!
//! Every section is optional, and they are in this order, which is the order of the wire:
//!
//! - `ports` are fields that hold a [`PortHandle`](sugarplum_models::PortHandle), each with its
//!   [`Disposition`](crate::message::Disposition).
//! - `body` is the NDR record, then the fields, each with its codec as in a request. `status body` has a status of success between
//!   the two. A reply without a body has no NDR record either.
//!
//! The size is that of the message without its out-of-line memory, or the least and the most that it can be, and is checked when
//! this compiles. The type is `Clone`, `Debug` and `PartialEq`, and takes the other traits from a `#[derive(Copy, Eq)]`, as a
//! request does.
//!
//! The macro also makes the reply's [`LAYOUT`](crate::routine::ReplyMessage::LAYOUT) and a decoder, both for the tests: they
//! read a recorded reply and compare its bytes with what the type makes of the values.
//!
//! # `structure!`
//!
//! A structure that messages hold, and its [`Words`](crate::body::Words): those of its fields, in their order.
//!
//! ```text
//! structure! {
//!     /// Where the Dock is, and why.
//!     DockFrame {
//!         /// The frame.
//!         frame: Rect<f32, Desktop>,
//!         // ...
//!     }
//! }
//! ```
//!
//! A field can name a codec, as in a message, but takes a fixed number of words, which is checked when this compiles. The type is
//! `Clone`, `Copy`, `Debug` and `PartialEq`, and takes `Eq` from a `#[derive(Eq)]` of its own.
//!
//! # `calls!`
//!
//! An enum with a variant for each request, declared by `request!` or by hand, and one with the reply to each of them. A variant
//! has the name of its request. `sugarplum-skylight-protocol-generator` writes the lists.
//!
//! ```text
//! calls! {
//!     /// A decoded request of a window's backing.
//!     BackingCall -> BackingReply {
//!         GetWindowBackingInfo,
//!         FlushRegion,
//!     }
//! }
//! ```
//!
//! The enum of the requests has the ids it decodes as `IDS`, a `decode` that is `None` for any other id, and an `encode`. A
//! variant's documentation is a link to its request. `LAYOUTS` has what the messages of each have on the wire.
//!
//! The enum of the replies has the same variants. Each holds what its request declares as its
//! [`Reply`](crate::routine::RequestMessage::Reply), and `payload` is the message that is sent, or `None` for a routine that
//! sends none. So many variants hold a `()` or a `bool`, and the variant is what says which request it answers. `read` is the
//! way back, for the tests.
//!
//! `request::Call`, which has every request, takes two more blocks: `groups` are variants that hold another
//! such enum, tried in order for an id that none of its own requests has, and `otherwise` is the variant for a request that
//! is not decoded. `decode` never returns that one, and `encode` is `None` for it. The enum of the replies has the groups
//! too, each with the group's enum of replies, and nothing for `otherwise`: a routine that is not decoded has no reply but an
//! error.
//!
//! # `wire!`
//!
//! The [`Field`] or [`Words`](crate::body::Words) of types that are carried as the number they hold.
//!
//! ```text
//! wire!(newtype Field: Pid, WindowId);
//! wire!(bitflags Field: EventFlags, EventMask);
//! wire!(newtype u64: SpaceId);
//! ```
//!
//! - `newtype Field` is for a tuple struct around another `Field`, such as a `u32`, and is that field's word.
//! - `bitflags Field` is for a `bitflags` set of a `u32`. It keeps the bits that have no name.
//! - `newtype u64` is for a tuple struct around a `u64`, which is two words: the low, then the high.
//!
//! A type that is converted on the way, or has a layout of its own, implements the trait by hand.

use crate::body::Field;
use crate::layout::Number;

/// Declare a request, as the [`macros`](crate::macros) module describes.
#[macro_export]
macro_rules! request {
    // The codec of a field, which is `Plain` if none is named.
    (@codec) => { $crate::body::Plain };
    (@codec $codec:ty) => { $codec };

    ($(#[$meta:meta])* $name:ident = $id:literal -> $reply:ty) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct $name;

        impl $crate::routine::RequestMessage for $name {
            const ID: $crate::MessageId = $crate::MessageId($id);
            type Reply = $reply;
            const LAYOUT: &'static [$crate::layout::FieldLayout] = &[];

            fn decode(_: &$crate::message::Message<'_>) -> Result<Self, $crate::message::MigError> {
                Ok(Self)
            }

            fn encode(&self) -> Vec<u8> {
                $crate::message::MessageBuilder::request(Self::ID).build()
            }
        }
    };

    // What the fields of a body are on the wire, and how a message of nothing else is read and written.
    (@layout { $($field:ident: $ty:ty $(as $codec:ty)?),+ }) => {
        &[$($crate::layout::FieldLayout::named(
            stringify!($field),
            <$crate::request!(@codec $($codec)?) as $crate::body::Codec<$ty>>::SHAPE,
        )),+]
    };
    (@decode $message:ident { $($field:ident: $ty:ty $(as $codec:ty)?),+ }) => {{
        const REGIONS: usize =
            0 $(+ <$crate::request!(@codec $($codec)?) as $crate::body::Codec<$ty>>::SHAPE.regions())+;
        let mut body = $crate::body::BodyReader::with_regions($message, REGIONS)?;
        let request = Self {$(
            $field: <$crate::request!(@codec $($codec)?) as $crate::body::Codec<$ty>>::read(&mut body)?,
        )+};
        body.finish()?;
        Ok(request)
    }};
    (@encode $request:ident $id:literal { $($field:ident: $ty:ty $(as $codec:ty)?),+ }) => {{
        let message = $crate::message::MessageBuilder::request($crate::MessageId($id)).ndr();
        $(let message = <$crate::request!(@codec $($codec)?) as $crate::body::Codec<$ty>>::write(
            &$request.$field,
            message,
        );)+
        message.build()
    }};

    ($(#[$meta:meta])* $name:ident = $id:literal -> $reply:ty {
        $($(#[$field_meta:meta])* $field:ident: $ty:ty $(as $codec:ty)?),+ $(,)?
    }) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq)]
        pub struct $name {
            $($(#[$field_meta])* pub $field: $ty,)+
        }

        impl $crate::routine::RequestMessage for $name {
            const ID: $crate::MessageId = $crate::MessageId($id);
            type Reply = $reply;
            const LAYOUT: &'static [$crate::layout::FieldLayout] =
                $crate::request!(@layout { $($field: $ty $(as $codec)?),+ });

            fn decode(message: &$crate::message::Message<'_>) -> Result<Self, $crate::message::MigError> {
                $crate::request!(@decode message { $($field: $ty $(as $codec)?),+ })
            }

            fn encode(&self) -> Vec<u8> {
                $crate::request!(@encode self $id { $($field: $ty $(as $codec)?),+ })
            }
        }
    };

    ($(#[$meta:meta])* $name:ident through $wire:ident = $id:literal -> $reply:ty {
        $($(#[$field_meta:meta])* $field:ident: $ty:ty $(as $codec:ty)?),+ $(,)?
    }) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq)]
        pub(crate) struct $wire {
            $($(#[$field_meta])* pub(crate) $field: $ty,)+
        }

        impl $wire {
            fn decode(message: &$crate::message::Message<'_>) -> Result<Self, $crate::message::MigError> {
                $crate::request!(@decode message { $($field: $ty $(as $codec)?),+ })
            }

            fn encode(&self) -> Vec<u8> {
                $crate::request!(@encode self $id { $($field: $ty $(as $codec)?),+ })
            }
        }

        impl $crate::routine::RequestMessage for $name {
            const ID: $crate::MessageId = $crate::MessageId($id);
            type Reply = $reply;
            const LAYOUT: &'static [$crate::layout::FieldLayout] =
                $crate::request!(@layout { $($field: $ty $(as $codec)?),+ });

            fn decode(message: &$crate::message::Message<'_>) -> Result<Self, $crate::message::MigError> {
                $wire::decode(message)?.try_into()
            }

            fn encode(&self) -> Vec<u8> {
                $wire::from(self).encode()
            }
        }
    };

    // The reply is a token tree because `ports` may not follow a type.
    ($(#[$meta:meta])* $name:ident = $id:literal -> $reply:tt
        ports { $($(#[$port_meta:meta])* $port:ident: MoveSend),+ $(,)? }
        body { $($(#[$field_meta:meta])* $field:ident: $ty:ty $(as $codec:ty)?),+ $(,)? }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq)]
        pub struct $name {
            $($(#[$port_meta])* pub $port: $crate::PortHandle,)+
            $($(#[$field_meta])* pub $field: $ty,)+
        }

        const _: () = assert!(
            0 $(+ <$crate::request!(@codec $($codec)?) as $crate::body::Codec<$ty>>::SHAPE.regions())+ == 0,
            "a request with ports can't have out-of-line regions"
        );

        impl $crate::routine::RequestMessage for $name {
            const ID: $crate::MessageId = $crate::MessageId($id);
            type Reply = $reply;
            const LAYOUT: &'static [$crate::layout::FieldLayout] = &[
                $($crate::layout::FieldLayout::named(
                    stringify!($port),
                    $crate::layout::Shape::Port($crate::message::Disposition::MoveSend),
                ),)+
                $($crate::layout::FieldLayout::named(
                    stringify!($field),
                    <$crate::request!(@codec $($codec)?) as $crate::body::Codec<$ty>>::SHAPE,
                ),)+
            ];

            fn decode(message: &$crate::message::Message<'_>) -> Result<Self, $crate::message::MigError> {
                let ([$($port),+], mut body) = $crate::body::BodyReader::with_ports(message)?;
                let request = Self {
                    $($port,)+
                    $($field: <$crate::request!(@codec $($codec)?) as $crate::body::Codec<$ty>>::read(&mut body)?,)+
                };
                body.finish()?;
                Ok(request)
            }

            fn encode(&self) -> Vec<u8> {
                let message = $crate::message::MessageBuilder::request(Self::ID)
                    $(.port(self.$port, $crate::message::Disposition::MoveSend))+
                    .ndr();
                $(let message = <$crate::request!(@codec $($codec)?) as $crate::body::Codec<$ty>>::write(
                    &self.$field,
                    message,
                );)+
                message.build()
            }
        }
    };
}

/// Declare a reply, as the [`macros`](crate::macros) module describes.
#[macro_export]
macro_rules! reply {
    ($(#[$meta:meta])* $name:ident for $request:ident, $least:literal $(to $most:literal)? bytes
        $(ports { $($(#[$port_meta:meta])* $port:ident: $port_disposition:ident),+ $(,)? })?
        $(body { $($(#[$field_meta:meta])* $field:ident: $ty:ty $(as $codec:ty)?),+ $(,)? })?
        $(status body { $($(#[$result_meta:meta])* $result:ident: $result_ty:ty $(as $result_codec:ty)?),+ $(,)? })?
    ) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq)]
        pub struct $name {
            $($($(#[$port_meta])* pub $port: $crate::PortHandle,)+)?
            $($($(#[$field_meta])* pub $field: $ty,)+)?
            $($($(#[$result_meta])* pub $result: $result_ty,)+)?
        }

        const _: () = {
            let layout = <$name as $crate::routine::ReplyMessage>::LAYOUT;
            // A size without a second one is the most too.
            let [.., most] = [$least $(, $most)?];
            assert!($crate::layout::least_size(layout) == $least, "the fields take another size");
            assert!($crate::layout::most_size(layout) == most, "the fields can take another size");
        };

        impl $crate::routine::ReplyMessage for $name {
            type Request = $request;
            const LAYOUT: &'static [$crate::layout::FieldLayout] = &[
                $($($crate::layout::FieldLayout::named(
                    stringify!($port),
                    $crate::layout::Shape::Port($crate::message::Disposition::$port_disposition),
                ),)+)?
                $($($crate::layout::FieldLayout::named(
                    stringify!($field),
                    <$crate::request!(@codec $($codec)?) as $crate::body::Codec<$ty>>::SHAPE,
                ),)+)?
                $(
                    $crate::layout::FieldLayout::STATUS,
                    $($crate::layout::FieldLayout::named(
                        stringify!($result),
                        <$crate::request!(@codec $($result_codec)?) as $crate::body::Codec<$result_ty>>::SHAPE,
                    ),)+
                )?
            ];

            fn encode(&self) -> Vec<u8> {
                let message = $crate::message::MessageBuilder::reply_to(
                    <$request as $crate::routine::RequestMessage>::ID,
                )
                $($(.port(self.$port, $crate::message::Disposition::$port_disposition))+)?;
                $(
                    let message = message.ndr();
                    $(let message = <$crate::request!(@codec $($codec)?) as $crate::body::Codec<$ty>>::write(
                        &self.$field,
                        message,
                    );)+
                )?
                $(
                    let message = message.ndr().value($crate::ReturnCode::SUCCESS.0);
                    $(let message = <$crate::request!(@codec $($result_codec)?) as $crate::body::Codec<$result_ty>>::write(
                        &self.$result,
                        message,
                    );)+
                )?
                message.build()
            }

            fn decode(message: &$crate::message::Message<'_>) -> Result<Self, $crate::message::MigError> {
                $crate::body::ReplyReader::read(message, Self::LAYOUT, |reply| Ok(Self {
                    $($($port: reply.port(),)+)?
                    $($($field: <$crate::request!(@codec $($codec)?) as $crate::body::Codec<$ty>>::read(
                        &mut reply.body,
                    )?,)+)?
                    $($($result: <$crate::request!(@codec $($result_codec)?) as $crate::body::Codec<$result_ty>>::read(
                        &mut reply.body,
                    )?,)+)?
                }))
            }
        }
    };
}

/// Declare a structure that messages hold, as the [`macros`](crate::macros) module describes.
#[macro_export]
macro_rules! structure {
    ($(#[$meta:meta])* $name:ident {
        $($(#[$field_meta:meta])* $field:ident: $ty:ty $(as $codec:ty)?),+ $(,)?
    }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct $name {
            $($(#[$field_meta])* pub $field: $ty,)+
        }

        impl $crate::body::Words for $name {
            const RUNS: &'static [$crate::layout::Run] = {
                const FIELDS: &[$crate::layout::Shape] =
                    &[$(<$crate::request!(@codec $($codec)?) as $crate::body::Codec<$ty>>::SHAPE),+];
                &$crate::layout::runs_in::<{ $crate::layout::count_in(FIELDS) }>(FIELDS)
            };

            fn read(body: &mut $crate::body::BodyReader<'_>) -> Result<Self, $crate::message::MigError> {
                Ok(Self {$(
                    $field: <$crate::request!(@codec $($codec)?) as $crate::body::Codec<$ty>>::read(body)?,
                )+})
            }

            fn write(self, message: $crate::message::MessageBuilder) -> $crate::message::MessageBuilder {
                $(let message = <$crate::request!(@codec $($codec)?) as $crate::body::Codec<$ty>>::write(
                    &self.$field,
                    message,
                );)+
                message
            }
        }
    };
}

/// The number that a type of one field holds, told from its constructor.
#[must_use]
pub const fn number_in<T: Field, S>(_: fn(T) -> S) -> Number {
    T::NUMBER
}

/// Declare the enums of a list of requests and of their replies, as the [`macros`](crate::macros) module describes.
#[macro_export]
macro_rules! calls {
    ($(#[$meta:meta])* $name:ident -> $replies:ident {
        $($request:ident),+ $(,)?
    }) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq)]
        pub enum $name {
            $(
                #[doc = concat!("[`", stringify!($request), "`].")]
                $request($request),
            )+
        }

        impl $name {
            /// The ids of the requests it decodes.
            pub const IDS: &[$crate::MessageId] =
                &[$(<$request as $crate::routine::RequestMessage>::ID),+];

            /// What the messages of each request have on the wire.
            pub const LAYOUTS: &[$crate::layout::RoutineLayout] =
                &[$($crate::layout::RoutineLayout::of::<$request>(stringify!($request))),+];

            /// Decode a request that passed the generic check, or `None` if `id` is not one of these.
            ///
            /// # Errors
            ///
            /// Returns the error the stub would reply when the arguments are wrong.
            pub fn decode(
                id: $crate::MessageId,
                message: &$crate::message::Message<'_>,
            ) -> Option<Result<Self, $crate::message::MigError>> {
                match id {
                    $(<$request as $crate::routine::RequestMessage>::ID => Some(
                        <$request as $crate::routine::RequestMessage>::decode(message).map(Self::$request),
                    ),)+
                    _ => None,
                }
            }

            /// The request as the relay forwards it.
            #[must_use]
            pub fn encode(&self) -> Vec<u8> {
                match self {
                    $(Self::$request(request) => $crate::routine::RequestMessage::encode(request),)+
                }
            }
        }

        #[doc = concat!("What the requests of [`", stringify!($name), "`] are answered with when they were carried out.")]
        #[derive(Clone, Debug, PartialEq)]
        pub enum $replies {
            $(
                #[doc = concat!("The reply to [`", stringify!($request), "`].")]
                $request(<$request as $crate::routine::RequestMessage>::Reply),
            )+
        }

        impl $replies {
            /// The reply payload, or `None` if there is no reply.
            #[must_use]
            pub fn payload(&self) -> Option<Vec<u8>> {
                match self {
                    $(Self::$request(reply) => $crate::routine::Reply::<$request>::payload(reply),)+
                }
            }

            /// The reply to the request `id` that `message` is, for the tests. `None` if none of these has `id`, or if it
            /// has no reply.
            ///
            /// # Errors
            ///
            /// Returns an error if the message is not laid out as the reply.
            pub fn read(
                id: $crate::MessageId,
                message: &$crate::message::Message<'_>,
            ) -> Option<Result<Self, $crate::message::MigError>> {
                match id {
                    $(<$request as $crate::routine::RequestMessage>::ID => {
                        <<$request as $crate::routine::RequestMessage>::Reply
                            as $crate::routine::Reply<$request>>::read(message)
                            .map(|reply| reply.map(Self::$request))
                    })+
                    _ => None,
                }
            }
        }
    };

    ($(#[$meta:meta])* $name:ident -> $replies:ident {
        $($request:ident),+ $(,)?
    }
    groups {
        $($(#[$group_meta:meta])* $group:ident($calls:ident -> $group_replies:ident)),+ $(,)?
    }
    otherwise {
        $(#[$other_meta:meta])* $other:ident($held:ty) $(,)?
    }) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq)]
        pub enum $name {
            $(
                #[doc = concat!("[`", stringify!($request), "`].")]
                $request($request),
            )+
            $($(#[$group_meta])* $group($calls),)+
            $(#[$other_meta])*
            $other($held),
        }

        impl $name {
            /// The ids of the requests it decodes itself, without those of its groups.
            pub const IDS: &[$crate::MessageId] =
                &[$(<$request as $crate::routine::RequestMessage>::ID),+];

            /// What the messages of each request have on the wire: its own, and then those of each group.
            pub const LAYOUTS: &[&[$crate::layout::RoutineLayout]] = &[
                &[$($crate::layout::RoutineLayout::of::<$request>(stringify!($request))),+],
                $($calls::LAYOUTS),+
            ];

            /// Decode a request that passed the generic check, or `None` if neither this enum nor one of its groups has `id`.
            pub(crate) fn decode(
                id: $crate::MessageId,
                message: &$crate::message::Message<'_>,
            ) -> Option<Result<Self, $crate::message::MigError>> {
                match id {
                    $(<$request as $crate::routine::RequestMessage>::ID => Some(
                        <$request as $crate::routine::RequestMessage>::decode(message).map(Self::$request),
                    ),)+
                    _ => None$(.or_else(|| Some($calls::decode(id, message)?.map(Self::$group))))+,
                }
            }

            #[doc = concat!("The request as the relay forwards it, or `None` for [`", stringify!($name), "::", stringify!($other), "`].")]
            #[must_use]
            pub fn encode(&self) -> Option<Vec<u8>> {
                match self {
                    $(Self::$request(request) => Some($crate::routine::RequestMessage::encode(request)),)+
                    $(Self::$group(call) => Some(call.encode()),)+
                    Self::$other(_) => None,
                }
            }
        }

        #[doc = concat!("What the requests of [`", stringify!($name), "`] are answered with when they were carried out.")]
        #[derive(Clone, Debug, PartialEq)]
        pub enum $replies {
            $(
                #[doc = concat!("The reply to [`", stringify!($request), "`].")]
                $request(<$request as $crate::routine::RequestMessage>::Reply),
            )+
            $(
                #[doc = concat!("A reply of [`", stringify!($group_replies), "`].")]
                $group($group_replies),
            )+
        }

        impl $replies {
            /// The reply payload, or `None` if there is no reply.
            #[must_use]
            pub fn payload(&self) -> Option<Vec<u8>> {
                match self {
                    $(Self::$request(reply) => $crate::routine::Reply::<$request>::payload(reply),)+
                    $(Self::$group(reply) => reply.payload(),)+
                }
            }

            /// The reply to the request `id` that `message` is, for the tests. `None` if neither this enum nor one of its
            /// groups has `id`, or if it has no reply.
            ///
            /// # Errors
            ///
            /// Returns an error if the message is not laid out as the reply.
            pub fn read(
                id: $crate::MessageId,
                message: &$crate::message::Message<'_>,
            ) -> Option<Result<Self, $crate::message::MigError>> {
                match id {
                    $(<$request as $crate::routine::RequestMessage>::ID => {
                        <<$request as $crate::routine::RequestMessage>::Reply
                            as $crate::routine::Reply<$request>>::read(message)
                            .map(|reply| reply.map(Self::$request))
                    })+
                    _ => None$(.or_else(|| Some($group_replies::read(id, message)?.map(Self::$group))))+,
                }
            }
        }
    };
}

/// Declare a type that wraps a number, as the generated files do for the ids, the quantities and the enums of the definitions.
#[macro_export]
macro_rules! newtype {
    ($(#[$doc:meta])* $name:ident($number:ty)) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
        #[repr(transparent)]
        pub struct $name(pub $number);
    };
}

/// Implement `Field` or `Words` for types that wrap a number or a set of flags, as the [`macros`](crate::macros) module
/// describes.
#[macro_export]
macro_rules! wire {
    (newtype Field: $($name:ty),+ $(,)?) => {$(
        impl $crate::body::Field for $name {
            const NUMBER: $crate::layout::Number = $crate::macros::number_in(Self);
            fn from_word(word: u32) -> Self {
                Self($crate::body::Field::from_word(word))
            }
            fn word(self) -> u32 {
                $crate::body::Field::word(self.0)
            }
        }
    )+};

    (bitflags Field: $($name:ty),+ $(,)?) => {$(
        impl $crate::body::Field for $name {
            const NUMBER: $crate::layout::Number = $crate::layout::Number::U32;
            fn from_word(word: u32) -> Self {
                Self::from_bits_retain(word)
            }
            fn word(self) -> u32 {
                self.bits()
            }
        }
    )+};

    (newtype u64: $($name:ty),+ $(,)?) => {$(
        /// A `u64`: its low word, then its high.
        impl $crate::body::Words for $name {
            const RUNS: &'static [$crate::layout::Run] = <u64 as $crate::body::Words>::RUNS;
            fn read(body: &mut $crate::body::BodyReader<'_>) -> Result<Self, $crate::message::MigError> {
                body.value().map(Self)
            }
            fn write(self, message: $crate::message::MessageBuilder) -> $crate::message::MessageBuilder {
                message.value(self.0)
            }
        }
    )+};

    (bitflags u64: $($name:ty),+ $(,)?) => {$(
        /// A `u64`: its low word, then its high.
        impl $crate::body::Words for $name {
            const RUNS: &'static [$crate::layout::Run] = <u64 as $crate::body::Words>::RUNS;
            fn read(body: &mut $crate::body::BodyReader<'_>) -> Result<Self, $crate::message::MigError> {
                body.value().map(Self::from_bits_retain)
            }
            fn write(self, message: $crate::message::MessageBuilder) -> $crate::message::MessageBuilder {
                message.value(self.bits())
            }
        }
    )+};
}

#[cfg(test)]
mod tests {
    use sugarplum_models::{PortHandle, WindowId};

    use crate::body::{
        BodyReader, InlineText, List, NoneIs, OutOfLine, OutOfLineList, Text, Words,
    };
    use crate::layout::{FieldLayout, Number, ReplyLayout, RoutineLayout, Run, Shape, least_size};
    use crate::message::{Disposition, Message, MessageBuilder, MigError};
    use crate::replies::NoReply;
    use crate::routine::{Reply, ReplyMessage, RequestMessage};

    request! {
        /// A request with a field of most codecs, and two out-of-line regions.
        #[derive(Eq)]
        Everything = 1 -> () {
            /// Words.
            window: WindowId,
            /// The first region.
            bytes: Vec<u8> as OutOfLine,
            /// A string between the counts of the two regions.
            name: Text as InlineText<0x80>,
            /// The second region.
            windows: Vec<WindowId> as OutOfLineList,
            /// A list, last.
            list: Vec<u32> as List<2>,
        }
    }

    request! {
        /// A bare header.
        Bare = 2 -> ()
    }

    request! {
        /// A request with two ports, and fields of two codecs.
        Ports = 6 -> ()
        ports {
            /// The first port.
            first: MoveSend,
            /// The second.
            second: MoveSend,
        }
        body {
            /// Words.
            window: WindowId,
            /// A string.
            name: Text as InlineText<0x80>,
        }
    }

    fn everything() -> Everything {
        Everything {
            window: WindowId(7),
            bytes: vec![1, 2, 3],
            name: "abc".into(),
            windows: vec![WindowId(8), WindowId(9)],
            list: vec![5, 6],
        }
    }

    #[test]
    fn fields_are_on_the_wire_in_the_order_of_the_type() {
        let expected = MessageBuilder::request(Everything::ID)
            .region(&[1, 2, 3])
            .region(&[8, 0, 0, 0, 9, 0, 0, 0])
            .ndr()
            .value([7_u32, 3])
            .value([0_u32, 4, u32::from_le_bytes(*b"abc\0")])
            .value(2_u32)
            .value([2_u32, 5, 6])
            .build();
        assert_eq!(everything().encode(), expected);
        let message = Message::parse(&expected).unwrap();
        assert_eq!(Everything::decode(&message), Ok(everything()));
    }

    /// A request of our own, which holds no window 0.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Named(WindowId);

    request! {
        /// What it has on the wire.
        #[derive(Copy, Eq)]
        Named through NamedWire = 7 -> () {
            /// The window.
            window: WindowId,
        }
    }

    impl TryFrom<NamedWire> for Named {
        type Error = MigError;

        fn try_from(NamedWire { window }: NamedWire) -> Result<Self, MigError> {
            let named = (window != WindowId(0)).then_some(Self(window));
            named.ok_or(MigError::CgFailure)
        }
    }

    impl From<&Named> for NamedWire {
        fn from(&Named(window): &Named) -> Self {
            Self { window }
        }
    }

    #[test]
    fn a_type_of_our_own_is_converted_after_the_checks_of_its_message() {
        let payload = |words: &[u32]| {
            let message = MessageBuilder::request(Named::ID).ndr();
            let message = words
                .iter()
                .fold(message, |message, &word| message.value(word));
            message.build()
        };
        assert_eq!(Named(WindowId(5)).encode(), payload(&[5]));
        let decode = |words: &[u32]| Named::decode(&Message::parse(&payload(words)).unwrap());
        assert_eq!(decode(&[5]), Ok(Named(WindowId(5))));
        assert_eq!(decode(&[0]), Err(MigError::CgFailure));
        assert_eq!(decode(&[0, 1]), Err(MigError::BadArguments));
        const WINDOW: &[Run] = &[Run::one(Number::U32)];
        let window = FieldLayout::named("window", Shape::Fixed(WINDOW));
        assert_eq!(Named::LAYOUT, [window]);
    }

    #[test]
    fn a_request_has_as_many_regions_as_its_codecs() {
        let one = MessageBuilder::request(Everything::ID)
            .region(&[])
            .ndr()
            .build();
        let message = Message::parse(&one).unwrap();
        assert_eq!(Everything::decode(&message), Err(MigError::BadArguments));
    }

    #[test]
    fn the_ports_of_a_request_are_before_its_ndr_record_and_its_fields() {
        let request = Ports {
            first: PortHandle(7),
            second: PortHandle(8),
            window: WindowId(5),
            name: "abc".into(),
        };
        #[rustfmt::skip]
        let expected = [
            0x8000_0000, 76, 0, 0, 0, 6, 2,
            7, 0, 0x11_0000,
            8, 0, 0x11_0000,
            0, 1, 5, 0, 4, u32::from_le_bytes(*b"abc\0"),
        ];
        let expected = expected.map(u32::to_le_bytes).concat();
        assert_eq!(request.encode(), expected);
        let message = Message::parse(&expected).unwrap();
        assert_eq!(Ports::decode(&message), Ok(request));
    }

    #[test]
    fn a_request_has_as_many_ports_as_it_names_and_each_is_a_moved_send_right() {
        let refused = |sent: &[Disposition], region: bool| {
            let ports = sent.iter().fold(
                MessageBuilder::request(Ports::ID),
                |message, &disposition| message.port(PortHandle(7), disposition),
            );
            let ports = if region { ports.region(&[]) } else { ports };
            let payload = ports.ndr().value(5_u32).string("abc").build();
            Ports::decode(&Message::parse(&payload).unwrap()).err()
        };
        use Disposition::{CopySend, MakeSend, MoveReceive, MoveSend, MoveSendOnce};
        assert_eq!(refused(&[MoveSend, MoveSend], false), None);
        for sent in [&[][..], &[MoveSend], &[MoveSend; 3]] {
            assert_eq!(refused(sent, false), Some(MigError::BadArguments));
        }
        for other in [CopySend, MakeSend, MoveReceive, MoveSendOnce] {
            for sent in [[other, MoveSend], [MoveSend, other]] {
                assert_eq!(refused(&sent, false), Some(MigError::TypeError));
            }
        }
        assert_eq!(refused(&[MoveSend], true), Some(MigError::TypeError));
    }

    #[test]
    fn a_request_without_fields_is_a_bare_header() {
        let payload = Bare.encode();
        assert_eq!(payload.len(), 24);
        assert_eq!(Bare::decode(&Message::parse(&payload).unwrap()), Ok(Bare));
    }

    reply! {
        /// A reply with ports, and fields of one word and of two.
        #[derive(Copy, Eq)]
        PortsReply for Bare, 84 bytes
        ports {
            /// A port of the server's.
            session: MakeSend,
            /// The first port.
            first: MoveSend,
            /// The second.
            second: CopySend,
        }
        body {
            /// Two words.
            long: u64,
            /// One word.
            window: WindowId,
        }
    }

    reply! {
        /// A reply with a status.
        #[derive(Copy, Eq)]
        ResultReply for Bare, 44 bytes
        status body {
            /// One word.
            window: WindowId,
            /// One byte and its padding.
            flag: bool,
        }
    }

    reply! {
        /// A reply that is only a port.
        #[derive(Copy, Eq)]
        PortReply for Bare, 40 bytes
        ports {
            /// The port.
            port: MoveSend,
        }
    }

    reply! {
        /// A reply with a status, and fields of variable length.
        #[derive(Eq)]
        ListsReply for Bare, 48 to 64 bytes
        status body {
            /// A string.
            name: Text as InlineText<6>,
            /// A list.
            list: Vec<WindowId> as List<2>,
        }
    }

    reply! {
        /// A reply with memory, and so without a status.
        #[derive(Eq)]
        MemoryReply for Bare, 76 bytes
        body {
            /// Some bytes.
            bytes: Vec<u8> as OutOfLine,
            /// Some words.
            windows: Vec<WindowId> as OutOfLineList,
        }
    }

    #[test]
    fn a_reply_has_the_codecs_of_a_request() {
        fn check<R: ReplyMessage + PartialEq + std::fmt::Debug>(reply: R, wanted: &[u8]) {
            assert_eq!(reply.encode(), wanted);
            let message = Message::parse(wanted).unwrap();
            assert_eq!(R::decode(&message), Ok(reply));
        }
        let lists = ListsReply {
            name: "abc".into(),
            list: vec![WindowId(7)],
        };
        let name = u32::from_le_bytes(*b"abc\0");
        let words = [0, 56, 0, 0, 0, 102, 0, 1, 0, 0, 4, name, 1, 7];
        check(lists, &words.map(u32::to_le_bytes).concat());
        let memory = MemoryReply {
            bytes: vec![1, 2, 3, 4],
            windows: vec![WindowId(7), WindowId(8)],
        };
        #[rustfmt::skip]
        let words = [
            0x8000_0000, 76, 0, 0, 0, 102, 2,
            0, 0, 0x100_0101, 4,
            4, 0, 0x100_0101, 8,
            0, 1, 4, 2,
            0x0403_0201, 7, 8,
        ];
        check(memory, &words.map(u32::to_le_bytes).concat());
    }

    #[test]
    fn a_reply_has_its_ports_the_ndr_record_and_its_fields_in_order() {
        let reply = PortsReply {
            session: PortHandle::SESSION,
            first: PortHandle(7),
            second: PortHandle(8),
            long: 0x4_0000_0003,
            window: WindowId(5),
        };
        #[rustfmt::skip]
        let expected = [
            0x8000_0000, 84, 0, 0, 0, 102, 3,
            0xffff_fffe, 0, 0x14_0000,
            7, 0, 0x11_0000,
            8, 0, 0x13_0000,
            0, 1, 3, 4, 5,
        ];
        assert_eq!(reply.encode(), expected.map(u32::to_le_bytes).concat());
    }

    structure! {
        /// A structure with fields of one word and of two, one of which can say that there is none.
        #[derive(Eq)]
        Structure {
            /// A flag.
            flag: bool,
            /// Two words.
            long: u64,
            /// One, or none.
            window: Option<WindowId> as NoneIs<0xffff_ffff>,
        }
    }

    #[test]
    fn a_structure_has_the_words_of_its_fields() {
        assert_eq!(
            Structure::RUNS,
            [Number::U8, Number::U64, Number::U32].map(Run::one)
        );
        let structure = |window| Structure {
            flag: true,
            long: 0x4_0000_0003,
            window,
        };
        for (window, word) in [(Some(WindowId(5)), 5), (None, u32::MAX)] {
            let message = MessageBuilder::request(Bare::ID).ndr();
            let payload = message.value(structure(window)).build();
            assert_eq!(
                payload[32..],
                [1, 3, 4, word].map(u32::to_le_bytes).concat()
            );
            let message = Message::parse(&payload).unwrap();
            let mut body = BodyReader::new(&message).unwrap();
            assert_eq!(body.value(), Ok(structure(window)));
            assert_eq!(body.finish(), Ok(()));
        }
    }

    #[test]
    fn plain_types_are_replies() {
        let payload = |words: &[u32]| -> Option<Vec<u8>> {
            Some(words.iter().flat_map(|word| word.to_le_bytes()).collect())
        };
        let status = [0, 36, 0, 0, 0, 102, 0, 1, 0];
        assert_eq!(Reply::<Bare>::payload(&()), payload(&status));
        // The three bytes after the boolean are 0.
        let yes = [0, 40, 0, 0, 0, 102, 0, 1, 0, 1];
        assert_eq!(Reply::<Bare>::payload(&true), payload(&yes));
        let no = [0, 40, 0, 0, 0, 102, 0, 1, 0, 0];
        assert_eq!(Reply::<Bare>::payload(&false), payload(&no));
        assert_eq!(Reply::<Bare>::payload(&NoReply), None);
        let port = PortReply {
            port: PortHandle(7),
        };
        assert_eq!(port.payload(), Some(port.encode()));
    }

    request! {
        /// A request that is answered with a boolean.
        Question = 3 -> bool
    }

    request! {
        /// A request that is not answered.
        Silent = 4 -> NoReply
    }

    request! {
        /// A request with a reply of its own.
        Port = 5 -> PortOfReply
    }

    reply! {
        /// The reply to it.
        #[derive(Copy, Eq)]
        PortOfReply for Port, 40 bytes
        ports {
            /// The port.
            port: MoveSend,
        }
    }

    calls! {
        /// Requests with each kind of reply.
        GroupCall -> GroupReply {
            Question,
            Silent,
            Port,
        }
    }

    calls! {
        /// A request, and the others in a group.
        AnyCall -> AnyReply {
            Bare,
        }
        groups {
            /// The others.
            Group(GroupCall -> GroupReply),
        }
        otherwise {
            /// None of them.
            Other(u32),
        }
    }

    #[test]
    fn the_reply_to_a_call_is_that_of_its_request() {
        assert_eq!(AnyReply::Bare(()).payload(), Reply::<Bare>::payload(&()));
        let yes = GroupReply::Question(true);
        assert_eq!(yes.payload(), Reply::<Question>::payload(&true));
        // The message id tells the replies of two requests apart that hold the same.
        assert_ne!(yes.payload(), Reply::<Bare>::payload(&true));
        assert_eq!(GroupReply::Silent(NoReply).payload(), None);
        let port = PortOfReply {
            port: PortHandle(7),
        };
        assert_eq!(GroupReply::Port(port).payload(), Some(port.encode()));
        for reply in [yes, GroupReply::Silent(NoReply), GroupReply::Port(port)] {
            let payload = reply.payload();
            assert_eq!(AnyReply::Group(reply).payload(), payload);
        }
    }

    #[test]
    fn a_call_is_decoded_by_the_enum_or_by_its_group() {
        assert_eq!(AnyCall::IDS, [Bare::ID]);
        assert_eq!(GroupCall::IDS, [Question::ID, Silent::ID, Port::ID]);
        for (id, bytes, call) in [
            (Bare::ID, Bare.encode(), AnyCall::Bare(Bare)),
            (
                Port::ID,
                Port.encode(),
                AnyCall::Group(GroupCall::Port(Port)),
            ),
        ] {
            let message = Message::parse(&bytes).unwrap();
            assert_eq!(AnyCall::decode(id, &message), Some(Ok(call.clone())));
            assert_eq!(call.encode(), Some(bytes));
        }
        let bare = Bare.encode();
        let message = Message::parse(&bare).unwrap();
        assert_eq!(AnyCall::decode(Everything::ID, &message), None);
        assert_eq!(AnyCall::Other(1).encode(), None);
    }

    #[test]
    fn a_layout_has_what_the_codecs_and_types_take() {
        const WORD: &[Run] = &[Run::one(Number::U32)];
        const BYTE: &[Run] = &[Run::one(Number::U8)];
        let word = Shape::Fixed(WORD);
        assert_eq!(
            Everything::LAYOUT,
            [
                FieldLayout::named("window", word),
                FieldLayout::named("bytes", Shape::Memory { unit: 1 }),
                FieldLayout::named("name", Shape::Text { max: 0x80 }),
                FieldLayout::named("windows", Shape::Memory { unit: 4 }),
                FieldLayout::named("list", Shape::List { item: WORD, max: 2 }),
            ]
        );
        assert_eq!(Bare::LAYOUT, []);
        let port = Shape::Port(Disposition::MoveSend);
        assert_eq!(
            Ports::LAYOUT[..2],
            [
                FieldLayout::named("first", port),
                FieldLayout::named("second", port)
            ]
        );
        assert_eq!(
            PortsReply::LAYOUT[0],
            FieldLayout::named("session", Shape::Port(Disposition::MakeSend))
        );
        let flag = Shape::Fixed(BYTE);
        assert_eq!(
            ResultReply::LAYOUT,
            [
                FieldLayout::STATUS,
                FieldLayout::named("window", word),
                FieldLayout::named("flag", flag)
            ]
        );
    }

    #[test]
    fn the_least_size_is_that_of_a_message_whose_fields_are_empty() {
        let empty = Everything {
            window: WindowId(0),
            bytes: vec![],
            name: Text::default(),
            windows: vec![],
            list: vec![],
        };
        // The string has its NUL, padded to a word.
        let size = least_size(Everything::LAYOUT);
        assert_eq!(empty.encode().len(), size + 4);
        assert_eq!(Bare.encode().len(), least_size(Bare::LAYOUT));
        assert_eq!(least_size(Ports::LAYOUT), 24 + 28 + 8 + 12);
    }

    #[test]
    fn an_enum_has_the_layouts_of_its_requests_and_of_its_groups() {
        let of = |layouts: &[RoutineLayout]| -> Vec<_> {
            layouts
                .iter()
                .map(|routine| (routine.id, routine.name, routine.reply))
                .collect()
        };
        let [own, group] = AnyCall::LAYOUTS else {
            panic!("one group");
        };
        assert_eq!(*group, GroupCall::LAYOUTS);
        let status = ReplyLayout::Fields(&[FieldLayout::STATUS]);
        assert_eq!(of(own), [(Bare::ID, "Bare", status)]);
        let [question, silent, port] = &of(group)[..] else {
            panic!("three requests");
        };
        assert!(matches!(question.2, ReplyLayout::Fields([_, flag]) if flag.name.is_none()));
        assert_eq!(*silent, (Silent::ID, "Silent", ReplyLayout::None));
        assert_eq!(
            port.2,
            ReplyLayout::Fields(PortOfReply::LAYOUT),
            "a reply declared with `reply!`"
        );
    }

    #[test]
    fn a_reply_is_read_back_and_only_with_its_own_descriptors_and_size() {
        fn read<T: ReplyMessage>(payload: &[u8]) -> Result<T, MigError> {
            T::decode(&Message::parse(payload).unwrap())
        }
        let ports = PortsReply {
            session: PortHandle::SESSION,
            first: PortHandle(7),
            second: PortHandle(8),
            long: 3,
            window: WindowId(5),
        };
        assert_eq!(read(&ports.encode()), Ok(ports));
        let result = ResultReply {
            window: WindowId(5),
            flag: true,
        };
        assert_eq!(read(&result.encode()), Ok(result));
        let port = PortReply {
            port: PortHandle(7),
        };
        assert_eq!(read(&port.encode()), Ok(port));

        let bad = Err(MigError::BadArguments);
        assert_eq!(read::<ResultReply>(&port.encode()), bad);
        let longer = MessageBuilder::reply_to(Bare::ID)
            .ndr()
            .value([0_u32, 5, 1, 1])
            .build();
        assert_eq!(read::<ResultReply>(&longer), bad);
        let copied = MessageBuilder::reply_to(Bare::ID)
            .port(PortHandle(7), Disposition::CopySend)
            .build();
        let wrong = Err(MigError::TypeError);
        assert_eq!(read::<PortReply>(&copied), wrong);
    }

    #[test]
    fn the_reply_to_an_id_is_read_by_the_enum_or_by_its_group() {
        let read = |id, payload: &[u8]| AnyReply::read(id, &Message::parse(payload).unwrap());
        for reply in [
            AnyReply::Bare(()),
            AnyReply::Group(GroupReply::Question(true)),
            AnyReply::Group(GroupReply::Port(PortOfReply {
                port: PortHandle(7),
            })),
        ] {
            let payload = reply.payload().unwrap();
            let id = match reply {
                AnyReply::Bare(()) => Bare::ID,
                AnyReply::Group(GroupReply::Question(_)) => Question::ID,
                AnyReply::Group(_) => Port::ID,
            };
            assert_eq!(read(id, &payload), Some(Ok(reply)));
        }
        let status = Reply::<Bare>::payload(&()).unwrap();
        assert_eq!(read(Silent::ID, &status), None, "it has no reply");
        assert_eq!(read(Everything::ID, &status), None, "no request has the id");
    }

    #[test]
    fn a_status_is_between_the_ndr_record_and_the_fields() {
        let reply = ResultReply {
            window: WindowId(5),
            flag: true,
        };
        let expected = [0, 44, 0, 0, 0, 102, 0, 1, 0, 5, 1];
        assert_eq!(reply.encode(), expected.map(u32::to_le_bytes).concat());
    }

    #[test]
    fn a_reply_without_a_body_has_no_ndr_record() {
        let reply = PortReply {
            port: PortHandle(7),
        };
        let expected = [0x8000_0000, 40, 0, 0, 0, 102, 1, 7, 0, 0x11_0000];
        assert_eq!(reply.encode(), expected.map(u32::to_le_bytes).concat());
    }
}
