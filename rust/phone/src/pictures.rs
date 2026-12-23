//! Answers `guccibot://image/ID` and `guccibot://icon/ID` with the pictures of the home in use, and with nothing else.

use std::time::Duration;

use percent_encoding::percent_decode_str;
use tauri::{
    AppHandle, Manager, UriSchemeResponder,
    http::{Response, StatusCode, header},
};

use crate::Phone;

/// Android has the page wait for each picture in turn, so one that doesn't come may not hold up the others for long.
const LONGEST: Duration = Duration::from_secs(20);

pub fn answer(app: &AppHandle, path: &str, answer: UriSchemeResponder) {
    let (app, asked) = (app.clone(), asked(path));
    tauri::async_runtime::spawn(async move {
        let found = match (asked, app.try_state::<Phone>()) {
            (Some((kind, id)), Some(phone)) => tokio::time::timeout(LONGEST, phone.homes.bytes(kind, &id)).await.ok(),
            _ => None,
        };
        let response = Response::builder().header(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
        let response = match found {
            // The kind comes from the home, and only a picture is one.
            Some(Ok(picture)) if picture.kind.starts_with("image/") => {
                response.header(header::CONTENT_TYPE, picture.kind).body(picture.data.to_vec())
            }
            _ => response.status(StatusCode::NOT_FOUND).body(vec![]),
        };
        answer.respond(response.unwrap_or_else(|_| Response::new(vec![])));
    });
}

/// What kind of picture and which one. The page sends both as one part, so `/image%2FID`. An ID is never a path, in case the
/// home ever uses it to find a file.
fn asked(path: &str) -> Option<(&'static str, String)> {
    let path = percent_decode_str(path.strip_prefix('/')?).decode_utf8().ok()?;
    let (kind, id) = path.split_once('/')?;
    let kind = ["image", "icon"].into_iter().find(|it| *it == kind)?;
    let is_plain = !id.is_empty() && id.chars().all(|it| it.is_ascii_alphanumeric() || "-_".contains(it));
    is_plain.then(|| (kind, id.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_pictures() {
        assert_eq!(asked("/image%2F0a-B_1"), Some(("image", "0a-B_1".into())));
        assert_eq!(asked("/icon/home"), Some(("icon", "home".into())));
    }

    #[test]
    fn nothing_else_gets_out() {
        for path in
            ["/", "/image", "/image%2F", "/file%2Fhome", "/icon%2F..%2F..%2Fphone.json", "/icon%2F%252E%252E", "/image%2F%ff"]
        {
            assert_eq!(asked(path), None, "{path}");
        }
    }
}
