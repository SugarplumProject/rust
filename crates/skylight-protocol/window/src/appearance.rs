//! How a window looks: its opacity, resolution, color space and shadow.

pub use crate::_generated::appearance::{replies::*, requests::*};

#[cfg(test)]
mod tests {
    use sugarplum_models::WindowId;
    use sugarplum_skylight_protocol_base::fields::Seconds;
    use sugarplum_skylight_protocol_base::message::Message;
    use sugarplum_skylight_protocol_base::routine::RequestMessage;

    use super::*;
    use crate::tests::recorded_request;

    #[test]
    fn a_window_alpha_is_a_window_an_opacity_and_seconds() {
        let request = SetWindowListAlpha {
            window: WindowId(0x3f),
            opacity: 0.5,
            duration: Seconds::from_secs_f32(0.25),
        };
        let bytes = recorded_request(
            SetWindowListAlpha::ID,
            &[0, 1, 0x3f, 0x3f00_0000, 0x3e80_0000],
        );
        assert_eq!(bytes.len(), 44);
        let message = Message::parse(&bytes).unwrap();
        assert_eq!(SetWindowListAlpha::decode(&message), Ok(request));
        assert_eq!(request.encode(), bytes);
    }
}
