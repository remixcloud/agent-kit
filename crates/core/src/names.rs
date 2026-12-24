//! Checks for every name that becomes part of an address, and the one way addresses are built.
//!
//! A name from an agent never joins a URL as text: it is checked here, then pushed as one
//! path segment, so `..`, `/`, `\`, `?` and `#` cannot reach another path.

use url::Url;

use crate::Error;

/// An app's name: lower case letters, digits and dashes, starting with a letter, at most 40.
pub fn check_app(name: &str) -> Result<(), Error> {
    let fine = (1..=40).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && !name.ends_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if fine {
        Ok(())
    } else {
        Err(Error::Input(format!(
            "`{}` is not a valid app name: use lower case letters, digits and dashes, starting with a letter",
            printable(name)
        )))
    }
}

/// An ID as the portal gives it: letters, digits, dashes and underscores.
fn is_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// A project's ID as the portal gives it.
pub fn check_project(id: &str) -> Result<(), Error> {
    if is_id(id) {
        Ok(())
    } else {
        Err(Error::Input(format!(
            "`{}` is not a project ID; list_projects names your projects",
            printable(id)
        )))
    }
}

/// An organization's ID as the portal gives it.
pub fn check_organization(id: &str) -> Result<(), Error> {
    if is_id(id) {
        Ok(())
    } else {
        Err(Error::Input(format!(
            "`{}` is not an organization ID; whoami lists them",
            printable(id)
        )))
    }
}

/// A domain such as `shop.example.com`, or a wildcard such as `*.example.com`.
pub fn check_host(host: &str) -> Result<(), Error> {
    let bare = host.strip_prefix("*.").unwrap_or(host);
    let labels: Vec<&str> = bare.split('.').collect();
    let fine = host.len() <= 253
        && labels.len() >= 2
        && labels.iter().all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        });
    if fine {
        Ok(())
    } else {
        Err(Error::Input(format!(
            "`{}` is not a domain; write it like shop.example.com, in lower case",
            printable(host)
        )))
    }
}

/// The address `base` plus `segments`, each pushed as one encoded path segment.
pub fn address(base: &Url, segments: &[&str]) -> Result<Url, Error> {
    let mut url = base.clone();
    url.path_segments_mut()
        .map_err(|()| Error::Input(format!("`{base}` cannot take a path")))?
        .pop_if_empty()
        .extend(segments);
    Ok(url)
}

/// A name with control characters dropped, safe to print in a message.
fn printable(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(80).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_names() {
        assert!(check_app("main").is_ok());
        assert!(check_app("web-2").is_ok());
        for bad in [
            "",
            "Main",
            "-x",
            "x-",
            "a/b",
            "..",
            "a\\b",
            "a?b",
            "a#b",
            "../../secrets",
        ] {
            assert!(check_app(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn organizations_and_hosts() {
        assert!(check_organization("0b1c-2d3e_4F").is_ok());
        for bad in ["", "..", "a/b", "a\\b", "a?b", "a b"] {
            assert!(check_organization(bad).is_err(), "{bad}");
        }
        assert!(check_host("shop.example.com").is_ok());
        assert!(check_host("*.example.com").is_ok());
        for bad in [
            "example",
            "Shop.example.com",
            "a..b",
            "-a.com",
            "a.com/x",
            "..\\..\\orgs\\abc",
            "a.com?x",
        ] {
            assert!(check_host(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn segments_never_climb_or_split() {
        let base = Url::parse("https://api.example:6443").unwrap();
        let url = address(&base, &["apis", "a", "..", "b/c", "d?e"]).unwrap();
        assert_eq!(url.path(), "/apis/a/b%2Fc/d%3Fe");
        let portal = Url::parse("https://app.example/api/").unwrap();
        assert_eq!(
            address(&portal, &["orgs", "x"]).unwrap().path(),
            "/api/orgs/x"
        );
    }
}
