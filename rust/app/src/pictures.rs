//! Answers `guccibot://image/ID` and `guccibot://icon/ID` with the pictures the bots have, and with nothing
//! else.

use percent_encoding::percent_decode_str;
use tauri::{
    UriSchemeResponder,
    http::{Response, StatusCode, header},
};

use crate::bots::Bots;

pub fn answer(bots: &Bots, path: &str, to: UriSchemeResponder) {
    let found = asked(path).map(|(what, id)| bots.picture(what, id));
    tauri::async_runtime::spawn(async move {
        let answer = Response::builder().header(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
        let found = match found {
            Some(found) => found.await,
            None => None,
        };
        let answer = match found {
            Some(it) => answer.header(header::CONTENT_TYPE, it.kind).body(it.data.to_vec()),
            None => answer.status(StatusCode::NOT_FOUND).body(vec![]),
        };
        to.respond(answer.unwrap());
    });
}

/// What kind of picture and which one. The page sends both as one part, so `/image%2FID`. An ID is never a
/// path, in case it's ever used to find a file.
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
        let paths = [
            "/",
            "/image",
            "/image%2F",
            "/file%2Fhome",
            "/icon%2F..%2F..%2Fsign-in.json",
            "/icon%2F%2Fetc%2Fhosts",
            "/icon/..%5Csign-in.json",
            "/icon%2F%252E%252E",
            "/icon%2FC:",
            "/image%2F%ff",
            "/image%2Fa%00",
        ];
        for path in paths {
            assert_eq!(asked(path), None, "{path}");
        }
    }
}
