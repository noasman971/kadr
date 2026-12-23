//! Preview frames served from a URI scheme of the app's own, `kadr-frame`: how
//! the front end gets frames by default (`invoke` stays measurable), since it
//! measured faster on the Android emulator (docs/android.md, "Measurements").
//!
//! Tauri's `invoke` reaches the back end through `postMessage` on Android (the
//! web view cannot hand a request's body to the app), and a large answer comes
//! back in two steps: Tauri tells the page through an `eval`, then the page
//! fetches the bytes. Here the page fetches the frame directly, a `GET` whose
//! query says what it wants (`?time=<ticks>&width=<px>&height=<px>`): one request
//! through `shouldInterceptRequest` on Android, WebView2's resource request
//! handler on Windows. The answer is the same bytes ([`crate::timed_frame`]).
//! The page is served from another origin (`http://tauri.localhost`), so the
//! answer allows every origin: it holds nothing but a picture of the open
//! project. It is never cached: after an edit, the same time shows another
//! picture.
//!
//! `&trial=<hex>` asks for the frame as an edit would make it (decision record
//! 0147): the bytes of the edit request's JSON, two hexadecimal digits each.
//! `&quick=1` takes a picture from a little before where that is quicker (decision
//! record 0074).

use std::collections::HashMap;

use kadr_app_backend::editing::EditRequest;
use kadr_core::media_asset::PictureSize;
use kadr_core::time::Timestamp;
use tauri::http::{Request, Response, StatusCode, header};
use tauri::{Manager, Runtime, UriSchemeContext, UriSchemeResponder};

use crate::app_state::MobileState;
use crate::command_error::{CommandError, CommandResult, ErrorCode};
use crate::commands::{bounded_side, wait_for};
use crate::timed_frame::RequestArrival;

/// The scheme: `http://kadr-frame.localhost/` on Android and Windows,
/// `kadr-frame://localhost/` elsewhere.
pub const FRAME_PROTOCOL_SCHEME: &str = "kadr-frame";

/// What a frame request asks for.
#[derive(Debug, Clone, PartialEq)]
struct FrameQuery {
    time: Timestamp,
    maximum_size: PictureSize,
    /// An edit under a finger, not made yet.
    trial: Option<Box<EditRequest>>,
    /// Whether a picture from a little before will do, if it is quicker.
    is_quick: bool,
}

/// Answers a request to the frame protocol, from another thread once the
/// engine has made the frame.
pub fn answer_frame_request<R: Runtime>(
    context: UriSchemeContext<'_, R>,
    request: Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    let arrival = RequestArrival::now();
    let query = match frame_query_of(request.uri().query().unwrap_or_default()) {
        Ok(query) => query,
        Err(error) => {
            responder.respond(failure_response(StatusCode::BAD_REQUEST, &error));
            return;
        }
    };
    let Some(state) = context.app_handle().try_state::<MobileState>() else {
        let error = CommandError::internal("the app is still starting");
        responder.respond(failure_response(StatusCode::SERVICE_UNAVAILABLE, &error));
        return;
    };
    let answer = state.engine.render_frame(
        query.time,
        query.maximum_size,
        query.trial,
        query.is_quick,
        arrival,
    );
    tauri::async_runtime::spawn(async move {
        let response = match wait_for(answer).await {
            Ok(bytes) => frame_response(bytes),
            Err(error) => failure_response(StatusCode::INTERNAL_SERVER_ERROR, &error),
        };
        responder.respond(response);
    });
}

/// The query `time=<ticks>&width=<px>&height=<px>`, read.
fn frame_query_of(query: &str) -> CommandResult<FrameQuery> {
    let fields: HashMap<&str, &str> = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .collect();
    let number = |name: &str| -> CommandResult<u64> {
        fields
            .get(name)
            .and_then(|value| value.parse().ok())
            .ok_or_else(|| {
                CommandError::new(
                    ErrorCode::InvalidRequest,
                    format!("a frame request needs a whole number `{name}`, got `{query}`"),
                )
            })
    };
    let side = |name: &str| -> CommandResult<u32> {
        let value = number(name)?;
        Ok(bounded_side(u32::try_from(value).unwrap_or(u32::MAX)))
    };
    Ok(FrameQuery {
        time: Timestamp::from_ticks(number("time")?),
        maximum_size: PictureSize {
            width_in_pixels: side("width")?,
            height_in_pixels: side("height")?,
        },
        trial: fields.get("trial").copied().map(trial_of).transpose()?,
        is_quick: fields.get("quick") == Some(&"1"),
    })
}

/// The edit request whose JSON `hexadecimal` spells.
fn trial_of(hexadecimal: &str) -> CommandResult<Box<EditRequest>> {
    let refused = |details: String| CommandError::new(ErrorCode::InvalidRequest, details);
    let bytes = hexadecimal
        .as_bytes()
        .chunks(2)
        .map(|digits| {
            std::str::from_utf8(digits)
                .ok()
                .filter(|digits| digits.len() == 2)
                .and_then(|digits| u8::from_str_radix(digits, 16).ok())
        })
        .collect::<Option<Vec<u8>>>()
        .ok_or_else(|| refused("a trial is spelt in hexadecimal digits".to_string()))?;
    serde_json::from_slice(&bytes)
        .map(Box::new)
        .map_err(|error| refused(format!("a trial is an edit request: {error}")))
}

fn frame_response(bytes: Vec<u8>) -> Response<Vec<u8>> {
    response_with(StatusCode::OK, "application/octet-stream", bytes)
}

/// A failure, as text: the front end shows it as the error's details.
fn failure_response(status: StatusCode, error: &CommandError) -> Response<Vec<u8>> {
    response_with(
        status,
        "text/plain; charset=utf-8",
        error.details.clone().into_bytes(),
    )
}

fn response_with(status: StatusCode, content_type: &str, body: Vec<u8>) -> Response<Vec<u8>> {
    let mut response = Response::new(body);
    *response.status_mut() = status;
    let headers = response.headers_mut();
    if let Ok(value) = content_type.parse() {
        headers.insert(header::CONTENT_TYPE, value);
    }
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        header::HeaderValue::from_static("*"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_time_and_the_size_and_keeps_the_size_within_bounds() {
        assert_eq!(
            frame_query_of("time=705600000&width=1080&height=99999").unwrap(),
            FrameQuery {
                time: Timestamp::from_ticks(705_600_000),
                maximum_size: PictureSize {
                    width_in_pixels: 1080,
                    height_in_pixels: 3840,
                },
                trial: None,
                is_quick: false,
            }
        );
        let quick = frame_query_of("time=0&width=1&height=1&quick=1").unwrap();
        assert!(quick.is_quick);
    }

    #[test]
    fn reads_an_edit_to_try() {
        let spelt: String = br#"{"type":"removeClips","clipIds":[7]}"#
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let query = frame_query_of(&format!("time=0&width=1&height=1&trial={spelt}")).unwrap();
        assert!(matches!(
            query.trial.as_deref(),
            Some(EditRequest::RemoveClips { .. })
        ));
        for refused in ["7b7", "zz", "7b7d"] {
            assert!(
                frame_query_of(&format!("time=0&width=1&height=1&trial={refused}")).is_err(),
                "{refused}"
            );
        }
    }

    #[test]
    fn refuses_a_query_without_a_number() {
        let error = frame_query_of("time=soon&width=1&height=1").unwrap_err();
        assert!(error.details.contains("`time`"), "{}", error.details);
        assert!(frame_query_of("").is_err());
    }

    #[test]
    fn answers_allow_the_page_s_origin() {
        let response = frame_response(vec![1, 2, 3]);
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN], "*");
        assert_eq!(
            response.headers()[header::CACHE_CONTROL],
            "no-store",
            "the same time shows another picture after an edit"
        );
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "application/octet-stream"
        );
    }
}
