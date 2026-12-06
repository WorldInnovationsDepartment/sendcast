//! Russian platforms are never supported (design decision 8). This list is checked against every
//! registered connector by the test below; it does not filter addresses people enter at run time.
//! Changes that add any of these platforms are not accepted. See `docs/connectors/README.md`,
//! "Never supported".

use super::{Connector, Descriptor};

/// Banned platform names, compared case-insensitively against a connector's id and name with
/// spaces, dots, dashes and underscores removed.
pub const NAMES: &[&str] = &[
    "vkontakte",
    "vk",
    "odnoklassniki",
    "ok",
    "dzen",
    "yandexzen",
    "rutube",
    "mailru",
    "mymailru",
    "yandex",
];

/// Banned host suffixes. A host matches when it equals the suffix or ends with `.` + suffix.
pub const HOST_SUFFIXES: &[&str] = &[
    "vk.com",
    "vk.ru",
    "vkontakte.ru",
    "userapi.com",
    "ok.ru",
    "dzen.ru",
    "rutube.ru",
    "mail.ru",
    "my.mail.ru",
    "yandex.ru",
    "yandex.com",
    "ya.ru",
    "ru",
    "su",
];

fn squash(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// The host part of an address or a bare host, lowercased.
fn host_of(s: &str) -> String {
    let s = s.trim().to_lowercase();
    let s = s.split_once("://").map(|(_, r)| r).unwrap_or(&s);
    let s = s.split(['/', '?', '#']).next().unwrap_or("");
    let s = s.rsplit_once('@').map(|(_, h)| h).unwrap_or(s);
    let s = s.split(':').next().unwrap_or("");
    s.trim_end_matches('.').to_string()
}

/// The banned suffix a host matches, if any.
pub fn banned_host(host_or_url: &str) -> Option<&'static str> {
    let h = host_of(host_or_url);
    if h.is_empty() {
        return None;
    }
    HOST_SUFFIXES.iter().copied().find(|suf| h == *suf || h.ends_with(&format!(".{suf}")))
}

/// The banned name an id or a name matches, if any.
pub fn banned_name(name: &str) -> Option<&'static str> {
    let n = squash(name);
    NAMES.iter().copied().find(|b| n == *b)
}

/// Every reason a declaration belongs to a banned platform, as `"<what> <value> matches <ban>"`.
pub fn violations(d: &Descriptor) -> Vec<String> {
    let mut v = vec![];
    for (what, value) in [("id", &d.id), ("name", &d.name)] {
        if let Some(b) = banned_name(value) {
            v.push(format!("{what} {value:?} matches the banned platform {b:?}"));
        }
    }
    let mut hosts: Vec<(&str, String)> = d.hosts.iter().map(|h| ("host", h.clone())).collect();
    if let Some(o) = &d.oauth {
        hosts.push(("developer portal", o.developer_portal.clone()));
    }
    for f in &d.login_fields {
        if let Some(s) = f.default.as_ref().and_then(|v| v.as_str()) {
            hosts.push(("default of login field", s.to_string()));
        }
    }
    for (what, value) in hosts {
        if let Some(b) = banned_host(&value) {
            v.push(format!("{what} {value:?} matches the banned host {b:?}"));
        }
    }
    v
}

/// Violations of every connector in `all`, each prefixed with the connector's id.
pub fn check_all(all: &[std::sync::Arc<dyn Connector>]) -> Vec<String> {
    all.iter()
        .flat_map(|c| {
            let d = c.descriptor();
            violations(&d).into_iter().map(move |v| format!("connector {}: {v}", d.id))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::connectors::{BUILTIN, fake::Fake};

    #[test]
    fn no_registered_connector_belongs_to_a_banned_platform() {
        let all: Vec<Arc<dyn Connector>> = BUILTIN.iter().map(|f| f()).collect();
        let v = check_all(&all);
        assert!(v.is_empty(), "banned platforms registered: {v:#?}");
    }

    #[test]
    fn a_connector_declaring_api_vk_com_fails() {
        let mut d = Fake::new("http://127.0.0.1:1").descriptor();
        d.id = "social".into();
        d.hosts = vec!["api.vk.com".into()];
        let v = violations(&d);
        assert_eq!(v.len(), 1, "{v:?}");
        assert!(v[0].contains("api.vk.com") && v[0].contains("vk.com"), "{v:?}");
    }

    #[test]
    fn names_portals_and_domains_are_matched() {
        assert_eq!(banned_name("VKontakte"), Some("vkontakte"));
        assert_eq!(banned_name("Mail.ru"), Some("mailru"));
        assert_eq!(banned_name("ok"), Some("ok"));
        assert_eq!(banned_name("bluesky"), None);
        assert_eq!(banned_host("https://dev.vk.com/apps"), Some("vk.com"));
        assert_eq!(banned_host("https://example.su/x"), Some("su"));
        assert_eq!(banned_host("rutube.ru"), Some("rutube.ru"));
        assert_eq!(banned_host("api.x.com"), None);
        assert_eq!(banned_host("graph.facebook.com"), None);
        // A host merely ending in the same letters is not banned.
        assert_eq!(banned_host("blok.com"), None);
        assert_eq!(banned_host("mastodon.guru"), None);

        let mut d = Fake::new("https://dev.ok.ru").descriptor();
        d.hosts = vec!["api.example.com".into()];
        assert!(violations(&d).iter().any(|v| v.starts_with("developer portal")));
    }
}
