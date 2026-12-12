//! Drawing backend. The loader defines what a mod may draw; a host decides
//! where it lands. No render hook exists yet, so the only backend the loader
//! ships is [`NullDraw`], which checks every call and then refuses it with
//! `UNSUPPORTED`. A stand-in host can draw into a record instead.

use larphook_core::error::{ErrorCode, LarpError, LarpResult};

/// One draw call, as a host saw it.
#[derive(Debug, Clone, PartialEq)]
pub enum DrawCall {
    Text {
        text: String,
        x: f32,
        y: f32,
        size: f32,
    },
    Rect {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    },
    Clear,
}

/// Longest text a mod may draw in one call.
pub const MAX_TEXT_BYTES: usize = 256;
/// Largest font size, in points.
pub const MAX_TEXT_SIZE: f32 = 200.0;
/// Largest shape edge, in points.
pub const MAX_SHAPE: f32 = 10_000.0;

/// The drawing side of the host.
pub trait DrawHost: Send + Sync {
    fn text(&self, text: String, x: f32, y: f32, size: f32) -> LarpResult<()>;
    fn rect(&self, x: f32, y: f32, width: f32, height: f32) -> LarpResult<()>;
    fn clear(&self) -> LarpResult<()>;
}

fn finite(name: &str, value: f32) -> LarpResult<()> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(LarpError::invalid(format!(
            "{name} must be a finite number"
        )))
    }
}

/// Refuse text a host must not receive. Every backend calls this first, so a
/// mod sees the same error with the real host and with a stand-in.
pub fn check_text(text: &str, x: f32, y: f32, size: f32) -> LarpResult<()> {
    if text.trim().is_empty() {
        return Err(LarpError::invalid("text must not be empty"));
    }
    if text.len() > MAX_TEXT_BYTES {
        return Err(LarpError::new(
            ErrorCode::LimitExceeded,
            format!("text must be 1 to {MAX_TEXT_BYTES} bytes"),
        ));
    }
    finite("x", x)?;
    finite("y", y)?;
    finite("size", size)?;
    if !(1.0..=MAX_TEXT_SIZE).contains(&size) {
        return Err(LarpError::invalid(format!(
            "size must be between 1 and {MAX_TEXT_SIZE}"
        )));
    }
    Ok(())
}

/// Refuse a rectangle a host must not receive.
pub fn check_rect(x: f32, y: f32, width: f32, height: f32) -> LarpResult<()> {
    finite("x", x)?;
    finite("y", y)?;
    finite("width", width)?;
    finite("height", height)?;
    if width < 0.0 || height < 0.0 || width > MAX_SHAPE || height > MAX_SHAPE {
        return Err(LarpError::invalid(format!(
            "width and height must be between 0 and {MAX_SHAPE}"
        )));
    }
    Ok(())
}

/// A backend that draws nothing. Every well-formed call is refused with
/// `UNSUPPORTED`, because no render hook exists: a mod sees the same answer in
/// the game as it does with no backend at all.
#[derive(Debug, Default, Clone, Copy)]
pub struct NullDraw;

impl NullDraw {
    pub fn new() -> Self {
        Self
    }
}

fn no_hook() -> LarpError {
    LarpError::new(
        ErrorCode::Unsupported,
        "there is no render hook: nothing can be drawn yet",
    )
}

impl DrawHost for NullDraw {
    fn text(&self, text: String, x: f32, y: f32, size: f32) -> LarpResult<()> {
        check_text(&text, x, y, size)?;
        Err(no_hook())
    }

    fn rect(&self, x: f32, y: f32, width: f32, height: f32) -> LarpResult<()> {
        check_rect(x, y, width, height)?;
        Err(no_hook())
    }

    fn clear(&self) -> LarpResult<()> {
        Err(no_hook())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_null_backend_refuses_every_well_formed_call() {
        let draw = NullDraw::new();
        assert_eq!(
            draw.text("Hello".to_owned(), 10.0, 20.0, 16.0)
                .unwrap_err()
                .code,
            ErrorCode::Unsupported
        );
        assert_eq!(
            draw.rect(1.0, 2.0, 3.0, 4.0).unwrap_err().code,
            ErrorCode::Unsupported
        );
        assert_eq!(draw.clear().unwrap_err().code, ErrorCode::Unsupported);
    }

    #[test]
    fn bad_text_and_bad_shapes_are_refused_before_the_hook_is_asked() {
        let draw = NullDraw::new();
        for result in [
            draw.text(String::new(), 0.0, 0.0, 12.0),
            draw.text("x".repeat(MAX_TEXT_BYTES + 1), 0.0, 0.0, 12.0),
            draw.text("ok".to_owned(), f32::NAN, 0.0, 12.0),
            draw.text("ok".to_owned(), 0.0, 0.0, 0.0),
            draw.rect(0.0, 0.0, -1.0, 2.0),
            draw.rect(0.0, 0.0, f32::INFINITY, 2.0),
        ] {
            assert!(result.is_err());
        }
    }
}
