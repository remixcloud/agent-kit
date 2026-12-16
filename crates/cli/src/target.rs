//! An app as commands name it: `<kind>/<name>`, such as `postgres/main`.

use std::fmt;
use std::str::FromStr;

/// An app's kind and name. The kind matches without regard to case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppName {
    pub kind: String,
    pub name: String,
}

impl FromStr for AppName {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        parse(text)
    }
}

impl fmt::Display for AppName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}/{}", self.kind.to_lowercase(), self.name)
    }
}

/// Splits `<kind>/<name>` and checks both parts are there.
fn parse(text: &str) -> Result<AppName, String> {
    let hint = || format!("`{text}` is not <kind>/<name>, such as postgres/main");
    let (kind, name) = text.trim().split_once('/').ok_or_else(hint)?;
    let (kind, name) = (kind.trim(), name.trim());
    if kind.is_empty() || name.is_empty() || name.contains('/') {
        return Err(hint());
    }
    Ok(AppName {
        kind: kind.to_string(),
        name: name.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_kind_and_name() {
        let app: AppName = "Postgres/main".parse().unwrap();
        assert_eq!(app.kind, "Postgres");
        assert_eq!(app.name, "main");
        assert_eq!(app.to_string(), "postgres/main");
        let app: AppName = " vminstance/web-1 ".parse().unwrap();
        assert_eq!(
            (app.kind.as_str(), app.name.as_str()),
            ("vminstance", "web-1")
        );
    }

    #[test]
    fn refuses_other_shapes() {
        for text in ["postgres", "/main", "postgres/", "a/b/c", ""] {
            assert!(text.parse::<AppName>().is_err(), "{text}");
        }
    }
}
