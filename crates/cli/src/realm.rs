//! The sign-in server's endpoints, checked before any token travels to them.

use remix_core::Error;
use remix_core::oidc::Provider;
use url::Url;

/// Reads the endpoints of the sign-in server at `issuer` and checks them.
pub async fn discover(web: &reqwest::Client, issuer: &str) -> Result<Provider, Error> {
    check_address("the sign-in server", issuer)?;
    let provider = Provider::discover(web, issuer).await?;
    check(&provider, issuer)?;
    Ok(provider)
}

/// True when tokens may travel to this address: https anywhere, plain http only on this machine.
pub fn is_safe(url: &Url) -> bool {
    let near = matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
    url.scheme() == "https" || (url.scheme() == "http" && near)
}

/// Refuses endpoints that name another issuer, or an address tokens must not travel to.
fn check(provider: &Provider, issuer: &str) -> Result<(), Error> {
    if trim_slash(&provider.issuer) != trim_slash(issuer) {
        return Err(Error::SignIn(format!(
            "the sign-in server at {issuer} calls itself {}",
            provider.issuer
        )));
    }
    let optional = [
        ("device sign-in", &provider.device_authorization_endpoint),
        ("sign-out", &provider.revocation_endpoint),
    ];
    let required = [
        ("browser sign-in", &provider.authorization_endpoint),
        ("token", &provider.token_endpoint),
    ];
    let named = optional
        .into_iter()
        .filter_map(|(name, address)| Some((name, address.as_ref()?)));
    for (name, address) in required.into_iter().chain(named) {
        check_address(&format!("the sign-in server's {name} address"), address)?;
    }
    Ok(())
}

/// Refuses an address that is not https, unless it is plain http on this machine.
fn check_address(name: &str, address: &str) -> Result<(), Error> {
    if Url::parse(address).is_ok_and(|url| is_safe(&url)) {
        return Ok(());
    }
    Err(Error::SignIn(format!(
        "{name}, {address}, is not an https address; tokens only travel over https"
    )))
}

/// The address without one trailing slash.
fn trim_slash(address: &str) -> &str {
    address.strip_suffix('/').unwrap_or(address)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ISSUER: &str = "https://id.example/realms/example";

    fn make_provider() -> Provider {
        Provider {
            issuer: ISSUER.into(),
            authorization_endpoint: format!("{ISSUER}/auth"),
            token_endpoint: format!("{ISSUER}/token"),
            device_authorization_endpoint: Some(format!("{ISSUER}/device")),
            end_session_endpoint: None,
            revocation_endpoint: Some(format!("{ISSUER}/revoke")),
            jwks_uri: format!("{ISSUER}/certs"),
        }
    }

    #[test]
    fn accepts_the_issuer_it_asked_for() {
        assert!(check(&make_provider(), ISSUER).is_ok());
        assert!(check(&make_provider(), &format!("{ISSUER}/")).is_ok());
        let mut slashed = make_provider();
        slashed.issuer.push('/');
        assert!(check(&slashed, ISSUER).is_ok());
        let mut bare = make_provider();
        bare.device_authorization_endpoint = None;
        bare.revocation_endpoint = None;
        assert!(check(&bare, ISSUER).is_ok());
    }

    #[test]
    fn refuses_another_issuer() {
        let mut provider = make_provider();
        provider.issuer = "https://elsewhere.example/realms/example".into();
        assert!(check(&provider, ISSUER).is_err());
        assert!(check(&make_provider(), &format!("{ISSUER}//")).is_err());
        assert!(check(&make_provider(), "https://id.example/realms/EXAMPLE").is_err());
    }

    #[test]
    fn refuses_an_endpoint_that_is_not_https() {
        let plain = "http://id.example/realms/example/token".to_string();
        let edits: [fn(&mut Provider, String); 4] = [
            |provider, address| provider.authorization_endpoint = address,
            |provider, address| provider.token_endpoint = address,
            |provider, address| provider.device_authorization_endpoint = Some(address),
            |provider, address| provider.revocation_endpoint = Some(address),
        ];
        for edit in edits {
            let mut provider = make_provider();
            edit(&mut provider, plain.clone());
            assert!(check(&provider, ISSUER).is_err());
            let mut near = make_provider();
            edit(&mut near, "http://127.0.0.1:8080/token".into());
            assert!(check(&near, ISSUER).is_ok());
            let mut broken = make_provider();
            edit(&mut broken, "not an address".into());
            assert!(check(&broken, ISSUER).is_err());
        }
    }

    #[test]
    fn plain_http_is_for_this_machine_only() {
        let safe = |text: &str| is_safe(&Url::parse(text).unwrap());
        assert!(safe("https://id.example"));
        assert!(safe("http://127.0.0.1:8080/realms/x"));
        assert!(safe("http://localhost/realms/x"));
        assert!(safe("http://[::1]:8080"));
        assert!(!safe("http://id.example"));
        assert!(!safe("http://127.0.0.1.example"));
        assert!(!safe("ftp://127.0.0.1"));
    }

    #[tokio::test]
    async fn never_asks_an_issuer_that_is_not_https() {
        let web = reqwest::Client::new();
        let refusal = discover(&web, "http://id.example/realms/example").await;
        assert!(matches!(refusal, Err(Error::SignIn(reason)) if reason.contains("https")));
    }
}
