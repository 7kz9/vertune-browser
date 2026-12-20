// Fixed allowlist for the internal origin. No filesystem paths from a request.
pub fn get(path: &str) -> Option<(&'static str, &'static [u8])> {
    let bytes: &'static [u8] = match path {
        "/art/mark.png" => return Some(("image/png", include_bytes!("../ui/art/mark.png"))),
        "/art/fjord.webp" => include_bytes!("../ui/art/fjord.webp"),
        "/art/ember.webp" => include_bytes!("../ui/art/ember.webp"),
        "/art/fjord-small.webp" => include_bytes!("../ui/art/fjord-small.webp"),
        "/art/ember-small.webp" => include_bytes!("../ui/art/ember-small.webp"),
        "/art/aurora.webp" => include_bytes!("../ui/art/aurora.webp"),
        "/art/aurora-small.webp" => include_bytes!("../ui/art/aurora-small.webp"),
        "/art/orbit.webp" => include_bytes!("../ui/art/orbit.webp"),
        "/art/orbit-small.webp" => include_bytes!("../ui/art/orbit-small.webp"),
        _ => return None,
    };
    Some(("image/webp", bytes))
}
#[test]
fn assets_are_embedded() {
    for name in ["fjord", "ember", "aurora", "orbit"] {
        for suffix in ["", "-small"] {
            let (mime, bytes) = get(&format!("/art/{name}{suffix}.webp")).unwrap();
            assert_eq!(mime, "image/webp");
            assert_eq!(&bytes[8..12], b"WEBP");
        }
    }
    assert_eq!(&get("/art/mark.png").unwrap().1[..4], b"\x89PNG");
    assert!(get("/art/../state.json").is_none());
}
