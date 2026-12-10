//! A post's platform identifier in one form per connector, so a target's `result_id`, a
//! discovered post and an export row compare equal (design §1.4).

/// The normalised identifier of `value` (an id, a URN or an address) for `connector`, or `None`
/// when nothing in it identifies a post.
///
/// LinkedIn keeps the kind with the number, because `share`, `ugcPost` and `activity` are
/// different id spaces: `urn:li:share:7` and `…-share-7-abcd` both become `share:7`. Every other
/// connector's identifier is the platform id itself.
pub fn normalise(connector: &str, value: &str) -> Option<String> {
    let v = value.trim();
    if v.is_empty() {
        return None;
    }
    match connector {
        "linkedin" | "linkedin_page" => linkedin(v),
        _ => Some(v.to_string()),
    }
}

const KINDS: [&str; 3] = ["share", "ugcPost", "activity"];

fn linkedin(v: &str) -> Option<String> {
    let v = v.replace("%3A", ":").replace("%3a", ":");
    // A URN, alone or inside an address (`/feed/update/urn:li:activity:N/`).
    if let Some(at) = v.find("urn:li:") {
        let rest = &v[at + 7..];
        let (kind, tail) = rest.split_once(':')?;
        let n: String = tail.chars().take_while(char::is_ascii_digit).collect();
        if KINDS.contains(&kind) && !n.is_empty() {
            return Some(format!("{kind}:{n}"));
        }
        return None;
    }
    // A post address: `linkedin.com/posts/<slug>_<words>-share-<N>-<suffix>`.
    for kind in KINDS {
        let marker = format!("-{kind}-");
        if let Some(at) = v.rfind(&marker) {
            let n: String = v[at + marker.len()..].chars().take_while(char::is_ascii_digit).collect();
            if !n.is_empty() {
                return Some(format!("{kind}:{n}"));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::normalise;

    #[test]
    fn linkedin_urns_and_addresses_agree() {
        let url = "https://www.linkedin.com/posts/jane-doe_sendcast-launch-share-7273001112223334445-aB1c";
        assert_eq!(normalise("linkedin", "urn:li:share:7273001112223334445"), normalise("linkedin", url));
        assert_eq!(normalise("linkedin", url).as_deref(), Some("share:7273001112223334445"));
        assert_eq!(
            normalise(
                "linkedin",
                "https://www.linkedin.com/posts/jane_words-ugcPost-7270000000000000001-Zz9x"
            )
            .as_deref(),
            Some("ugcPost:7270000000000000001")
        );
        assert_eq!(
            normalise(
                "linkedin",
                "https://www.linkedin.com/feed/update/urn%3Ali%3Aactivity%3A7270000000000000002/"
            )
            .as_deref(),
            Some("activity:7270000000000000002")
        );
        assert_ne!(
            normalise("linkedin", "urn:li:share:5"),
            normalise("linkedin", "urn:li:ugcPost:5"),
            "different id spaces stay apart"
        );
        assert_eq!(normalise("linkedin", "https://www.linkedin.com/in/jane"), None);
    }

    #[test]
    fn other_connectors_keep_the_platform_id() {
        assert_eq!(normalise("x", " 1850000000000000000 ").as_deref(), Some("1850000000000000000"));
        assert_eq!(normalise("youtube", "dQw4w9WgXcQ").as_deref(), Some("dQw4w9WgXcQ"));
        assert_eq!(normalise("x", ""), None);
    }
}
