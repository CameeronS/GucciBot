//! Answers `guccibot://image/ID` and `guccibot://icon/ID` with the pictures the bots have in memory, and with
//! nothing else.

use percent_encoding::percent_decode_str;
use tauri::http::{Response, StatusCode, header};

use crate::bot::Seat;

pub fn answer(seat: &Seat, path: &str) -> Response<Vec<u8>> {
    let answer = Response::builder().header(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    let found = match asked(path) {
        Some(("image", id)) => seat.image(&id),
        Some(("icon", id)) => seat.icon(&id).map(|icon| ("image/png", icon)),
        _ => None,
    };
    match found {
        Some((kind, data)) => answer.header(header::CONTENT_TYPE, kind).body(data.to_vec()),
        None => answer.status(StatusCode::NOT_FOUND).body(vec![]),
    }
    .unwrap()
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
