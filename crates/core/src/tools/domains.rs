//! The tools that list, add and remove an organization's domains. Each domain comes with its page in the
//! panel and the one thing to do next, so an agent passes on a step and not a state.

use serde_json::{Map, Value, json};

use super::portal::pick;
use super::specs::{AddDomain, InOrganization, RemoveDomain};
use super::{Session, parse};
use crate::Error;
use crate::names::check_host;

/// Whom a person writes to when only we can help.
const WRITE_US: &str = "the person writes to hello@remixcloud.com with its name.";

/// What a person does where they bought the domain, to use our nameservers.
const SET_NAMESERVERS: &str = "Where the person bought the domain, they first look for DNSSEC. If it is on, they turn it off and wait a day. Then they set exactly the names in `nameservers` and remove every other.";

/// What a person with a site at the domain does better.
const SITE_FIRST: &str = "If people open a site at the domain today, it is better to connect it with records first, which the person can still choose on the page at `link`, and to change to our nameservers once the site works here. With new nameservers alone, some people can't open it for up to two days.";

/// What happens to the domain's mail before that.
const MAIL_FIRST: &str = "If the domain has mail, they first make sure its mail records are on the page at `link`, or mail stops arriving.";

/// What keeps that mail arriving while nobody knows yet whose the domain is.
const PROOF_FIRST: &str = "Its DNS here stays empty until the domain is proven, which the change of the nameservers does too. So if it has mail, they first add the TXT record in `ownRecords` at the DNS the domain has now, and change the nameservers only once `proof.state` reads `proven`.";

/// What a person does at the DNS of theirs.
const ADD_RECORDS: &str = "At their DNS, the person adds each record in `ownRecords`.";

/// Which of those records a DNS may need in place of another.
const INSTEAD: &str =
    "One with `instead` true is only for a DNS that has no ALIAS, ANAME or flattened CNAME.";

/// The kinds of step the panel has too. A test puts the same domains to both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(serde::Deserialize), serde(rename_all = "lowercase"))]
enum Step {
    /// Nothing is left to do.
    Done,
    /// Only time is missing.
    Wait,
    /// The person changes the nameservers where they bought the domain.
    Nameservers,
    /// The person turns DNSSEC off where they bought the domain.
    Dnssec,
    /// The person adds records at their DNS.
    Records,
    /// The domain had our nameservers before it was added, so the person shows at another DNS that it is theirs.
    Prove,
    /// The person takes the domain from our nameservers to their DNS.
    Leave,
    /// The person lets our certificates in with a CAA record.
    Caa,
    /// The person chooses what an address opens.
    Choose,
    /// An app's settings hold the name, or have to.
    Settings,
    /// Only the owner of the domain around this name can add it.
    Owner,
    /// Only we can help.
    Write,
}

/// A step, and the words an agent passes on.
type Next = (Step, String);

pub async fn list_domains(session: &Session, input: Value) -> Result<Value, Error> {
    let args: InOrganization = parse(input)?;
    let organization = pick(session, args.organization).await?;
    let mut answer = session.portal.domains(&organization).await?;
    for domain in answer["domains"].as_array_mut().into_iter().flatten() {
        guide(session, &organization, domain);
    }
    Ok(answer)
}

pub async fn add_domain(session: &Session, input: Value) -> Result<Value, Error> {
    let args: AddDomain = parse(input)?;
    let organization = pick(session, args.organization.clone()).await?;
    let mut domain = session
        .portal
        .add_domain(&organization, &write_body(&args)?)
        .await?;
    guide(session, &organization, &mut domain);
    Ok(domain)
}

pub async fn remove_domain(session: &Session, input: Value) -> Result<Value, Error> {
    let args: RemoveDomain = parse(input)?;
    if args.confirm_host != args.host {
        return Err(Error::Refused(
            "confirm_host must repeat the domain exactly; ask the person to confirm".into(),
        ));
    }
    let organization = pick(session, args.organization.clone()).await?;
    let host = args.host.trim().to_lowercase();
    let project = args.project.as_deref();
    let before = match session.portal.domain(&organization, &host, project).await {
        Ok(domain) => Some(domain),
        Err(error) if error.is_missing() => None,
        Err(error) => return Err(error),
    };
    session
        .portal
        .remove_domain(&organization, &host, project)
        .await?;
    Ok(json!({
        "removed": host,
        "next": describe_removed(before.as_ref(), &host),
    }))
}

/// What the API gets for a new domain. A field the call leaves out stays out, so the API picks.
fn write_body(args: &AddDomain) -> Result<Value, Error> {
    let host = args.host.trim().to_lowercase();
    check_host(&host)?;
    if args.target.is_some() != args.to.is_some() {
        return Err(Error::Input(
            "pass `target` and `to` together, or neither for a domain that has only DNS records"
                .into(),
        ));
    }
    let fields = [
        ("host", json!(host)),
        ("target", json!(args.target)),
        ("to", json!(args.to)),
        ("port", json!(args.port)),
        ("kind", json!(args.kind)),
        ("permanent", json!(args.permanent)),
        ("way", json!(args.way)),
        ("project", json!(args.project)),
    ];
    let body: Map<String, Value> = fields
        .into_iter()
        .filter(|(_, value)| !value.is_null())
        .map(|(name, value)| (name.to_string(), value))
        .collect();
    Ok(Value::Object(body))
}

/// Adds the domain's page in the panel and the next step to what the API answered.
fn guide(session: &Session, organization: &str, domain: &mut Value) {
    let Some(host) = domain["host"].as_str() else {
        return;
    };
    let mut page = format!("orgs/{organization}/domains/{host}");
    if domain["project"]["main"] == false
        && let Some(project) = domain["project"]["name"].as_str()
    {
        page.push_str(&format!("?project={project}"));
    }
    domain["link"] = json!(session.portal.panel_link(&page));
    let (_, words) = describe_next(domain);
    domain["next"] = json!(words);
}

/// The one thing to do next, in the panel's order: whose domain it is, then how it connects, then its addresses.
fn describe_next(domain: &Value) -> Next {
    let proof = &domain["proof"];
    let state = proof["state"].as_str().unwrap_or_default();
    if state != "proven"
        && let Some(next) = describe_rival(domain)
    {
        return next;
    }
    let (step, way) = describe_way(domain);
    match state {
        "failing" => {
            let until = proof["stopsAt"].as_str().unwrap_or("a few days from now");
            let works = if is_sealed(domain) {
                format!("It stops at {until}.")
            } else {
                format!("It works as before until {until} and then stops.")
            };
            (
                step,
                format!("The proof that the domain is the person's is gone. {works} {way}"),
            )
        }
        "dropped" => (
            step,
            format!(
                "The domain stopped, since its proof was gone for a week. Their apps keep running. It comes back with the proof. {way}{}",
                describe_named(domain)
            ),
        ),
        "proven" if is_leaving(domain) => (
            Step::Leave,
            format!(
                "It works as before, still with our nameservers. First, the person copies every record under \"DNS records\" on the page at `link` to their new DNS, those for mail among them. Then they add each record in `ownRecords` there. {INSTEAD} Last, where they bought the domain, they set the nameservers of the new DNS. If the nameservers change before that, whatever is not copied stops, mail too."
            ),
        ),
        "proven" if is_sealed(domain) => (step, way),
        // Its old proof holds until the zone is there and the nameservers are ours.
        "proven"
            if domain["way"] == "nameservers"
                && (domain["zone"] != "ready" || is_moving(domain)) =>
        {
            (step, format!("It works as before. {way}"))
        }
        "proven" => describe_addresses(domain),
        _ if step == Step::Nameservers && has_addresses(domain) => {
            (step, format!("{way} {SITE_FIRST}"))
        }
        _ => (step, way),
    }
}

/// What a stopped domain needs besides its proof when apps name it, since an app takes a domain only when somebody
/// changes its settings.
fn describe_named(domain: &Value) -> &'static str {
    match domain["apps"].as_array().map(Vec::as_slice) {
        None | Some([]) => "",
        Some(_) => {
            " Once it is back, take it out of the settings of each app in `apps`, save, and put it in again, or it does not open there."
        }
    }
}

/// True for a domain with our nameservers and DNSSEC on. We see that only once the nameservers are ours.
fn is_sealed(domain: &Value) -> bool {
    domain["way"] == "nameservers" && domain["proof"]["problem"] == "dnssec_on"
}

/// The step for a name that somebody else has, or nothing. No record of the person's changes that.
fn describe_rival(domain: &Value) -> Option<Next> {
    match domain["proof"]["problem"].as_str() {
        Some("taken") => Some((
            Step::Write,
            format!(
                "Another account showed first that this domain is theirs, so no record helps here. If it belongs to this person, {WRITE_US}"
            ),
        )),
        Some("inside_ours") => Some((
            Step::Owner,
            "It is a name inside a domain whose DNS RemixCloud runs already. Only the owner of that domain can add it, under that domain.".into(),
        )),
        _ => None,
    }
}

/// What proves the domain, by the way it connects.
fn describe_way(domain: &Value) -> Next {
    let seen = describe_seen(domain);
    if domain["way"] == "nameservers" {
        if domain["zone"] == "refused" {
            return (
                Step::Write,
                format!(
                    "RemixCloud could not make the DNS of this domain. The nameservers stay as they are, and {WRITE_US}"
                ),
            );
        }
        if domain["zone"] == "unproven" && has_proof(domain) {
            return prove_elsewhere(seen);
        }
        if domain["nameservers"].is_null() {
            return (Step::Wait, "RemixCloud makes the DNS of this domain, in about a minute. Call list_domains again for its nameservers. The person changes nothing until then. When it takes longer, nobody could tell us yet which nameservers the domain has today. We keep trying.".into());
        }
        if is_sealed(domain) {
            return (Step::Dnssec, "Our nameservers are set, and DNSSEC is still on where the person bought the domain. It is a seal that only fits the old nameservers, so many people can't open the domain. The person turns it off there, and changes nothing else.".into());
        }
        let first = if domain["zone"] == "empty" && has_proof(domain) {
            format!("{MAIL_FIRST} {PROOF_FIRST}")
        } else {
            MAIL_FIRST.into()
        };
        return (
            Step::Nameservers,
            format!(
                "{SET_NAMESERVERS}{seen} {first} We see new nameservers within a day, often sooner, and it can take up to two days until everybody does."
            ),
        );
    }
    // Its DNS is a zone here, whoever added the domain first, so there is no place for a record yet.
    if domain["proof"]["state"] == "waiting" && domain["proof"]["problem"] == "our_zone" {
        return prove_elsewhere("");
    }
    if has_proof(domain) {
        (
            Step::Records,
            format!(
                "{ADD_RECORDS} {INSTEAD}{seen} The TXT record stays for good. We look every minute at first, and new records often show within the hour."
            ),
        )
    } else {
        (
            Step::Wait,
            "The TXT record that proves the domain is ready in about a minute. Call list_domains again for it.".into(),
        )
    }
}

/// The step for a domain that has our nameservers, which show nobody whose it is.
fn prove_elsewhere(seen: &str) -> Next {
    (
        Step::Prove,
        format!(
            "The domain uses RemixCloud's nameservers already, since before it was added. So nobody can tell whose it is, and its DNS stays empty until then. Where the person bought it, they set the nameservers of that company again, and add the TXT record in `ownRecords` at its DNS.{seen} It can take up to two days until we see it, and then `next` goes on. If they can't do that, {WRITE_US}"
        ),
    )
}

/// True once the record that proves the domain is there to pass on.
fn has_proof(domain: &Value) -> bool {
    domain["ownRecords"]
        .as_array()
        .is_some_and(|records| records.iter().any(|record| record["purpose"] == "proof"))
}

/// What our last look found that the person can put right, as a sentence to add.
fn describe_seen(domain: &Value) -> &'static str {
    match domain["proof"]["problem"].as_str() {
        Some("wrong_record") => {
            " We see a TXT record with this name, but with another value: they copy the value again and remove the other record."
        }
        Some("our_zone") => {
            " The domain uses RemixCloud's nameservers now, so first they set the nameservers they had before."
        }
        Some("mixed_nameservers") => {
            " We see only one of these nameservers, or others beside them."
        }
        _ => "",
    }
}

/// The step for the address that needs one most: what the person can do comes before what only we can, and that
/// before what only takes time.
fn describe_addresses(domain: &Value) -> Next {
    let addresses = domain["addresses"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    if addresses.is_empty() {
        let alone = if domain["way"] == "nameservers" {
            " A domain for mail and other DNS records alone needs none."
        } else {
            ""
        };
        return (
            Step::Choose,
            format!(
                "It is connected, and no app is behind it yet. add_domain with a target puts one there, or the person does on the page at `link`.{alone}"
            ),
        );
    }
    let mut steps: Vec<Next> = addresses
        .iter()
        .filter(|address| address["state"] != "serving")
        .map(|address| describe_stuck(domain, address))
        .collect();
    steps.sort_by_key(|(step, _)| match step {
        Step::Write => 1,
        Step::Wait => 2,
        _ => 0,
    });
    steps
        .into_iter()
        .next()
        .unwrap_or_else(|| (Step::Done, "Nothing to do. It works.".into()))
}

/// The step for one address that does not serve.
fn describe_stuck(domain: &Value, address: &Value) -> Next {
    let host = address["host"].as_str().unwrap_or_default();
    let has_records = domain["way"] == "records";
    match address["problem"].as_str() {
        // The nameservers are ours, so only copies of the old DNS lead elsewhere.
        Some("not_pointing") if domain["way"] == "nameservers" => (
            Step::Wait,
            format!(
                "The nameservers are set, and {host} is on its way. Others keep a copy of the old DNS for a while, so it can take up to two days until everybody gets there. The person changes nothing."
            ),
        ),
        // One that waits for no reason we know of waits for its record.
        problem
            if problem == Some("not_pointing")
                || (problem.is_none() && has_records && address["state"] == "waiting") =>
        {
            (
                Step::Records,
                format!(
                    "{host} does not lead to RemixCloud yet. {ADD_RECORDS} {INSTEAD} An old record of the same name goes, and so does a proxy in front of it, such as the orange cloud at Cloudflare."
                ),
            )
        }
        Some("caa_blocks") => (
            Step::Caa,
            format!(
                "A CAA record says who may secure {host} with https, and we aren't on it. The person adds one more CAA record with the tag issue and the value letsencrypt.org, and leaves the others."
            ),
        ),
        Some("target_missing") => (
            Step::Choose,
            format!(
                "What {host} pointed at is gone. The person picks something else on the page at `link`, or you remove {host} and add it again."
            ),
        ),
        Some("served_by_app") => (
            Step::Settings,
            format!(
                "{host} is in the settings of one of the apps in `apps` already. Take it out there, or remove it here."
            ),
        ),
        Some("shared_cluster") => (
            Step::Settings,
            format!("The cluster behind {host} also needs that name in the hosts of its settings."),
        ),
        Some(_) => (
            Step::Write,
            format!(
                "Something is wrong on RemixCloud's side with {host}. Nothing the person changes helps, so {WRITE_US}"
            ),
        ),
        None => (
            Step::Wait,
            format!(
                "RemixCloud sets up {host} with https, which takes a few minutes. Call list_domains again then."
            ),
        ),
    }
}

/// True for a domain that goes to the person's DNS and still has our nameservers.
fn is_leaving(domain: &Value) -> bool {
    domain["way"] == "records" && has_zone(domain)
}

/// True for a proven domain that moves to our nameservers and still has others, as far as we can tell.
fn is_moving(domain: &Value) -> bool {
    !domain["proof"]["problem"].is_null()
}

fn has_addresses(domain: &Value) -> bool {
    domain["addresses"]
        .as_array()
        .is_some_and(|addresses| !addresses.is_empty())
}

/// True while we run a DNS zone for the domain, or make one.
fn has_zone(domain: &Value) -> bool {
    domain["zone"] == "ready" || domain["zone"] == "making"
}

/// What the person does after a removal. `domain` is what it was, or nothing for an address under one.
fn describe_removed(domain: Option<&Value>, host: &str) -> String {
    match domain {
        None => format!(
            "{host} stops within about a minute. Its domain and the other addresses stay. If the domain has records at the person's DNS, they can remove the one for {host}."
        ),
        Some(domain) if domain["way"] == "nameservers" || has_zone(domain) => format!(
            "It stops within about a minute, and so do its DNS records and its mail, since {host} uses our nameservers. If it is still to be used, the person sets other nameservers where they bought it, right away."
        ),
        Some(_) => "It stops within about a minute. The person can now remove its records at their DNS, the TXT record too.".into(),
    }
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;
    use crate::portal::{explain, explain_rule};

    /// What an agent passes to `add_domain`, and what the API must get for it. The API's tests post each body.
    #[derive(Deserialize)]
    struct Shared {
        requests: Vec<Request>,
        refusals: Vec<String>,
        rules: Vec<String>,
        domain: Value,
        states: Vec<State>,
    }

    /// A domain by what differs from the plain one, and the step it needs.
    #[derive(Deserialize)]
    struct State {
        name: String,
        step: Step,
        domain: Map<String, Value>,
    }

    #[derive(Deserialize)]
    struct Request {
        input: Value,
        body: Value,
    }

    fn read_shared() -> Shared {
        serde_json::from_str(include_str!("../../domains.json")).unwrap()
    }

    #[test]
    fn sends_what_the_api_takes() {
        for Request { input, body } in read_shared().requests {
            let args: AddDomain = parse(input.clone()).unwrap();
            assert_eq!(write_body(&args).unwrap(), body, "{input}");
        }
    }

    #[test]
    fn has_words_for_each_refusal_of_the_api() {
        let Shared {
            refusals, rules, ..
        } = read_shared();
        for code in refusals {
            assert!(explain(&code).is_some(), "{code}");
        }
        for rule in rules {
            assert!(explain_rule(&rule).is_some(), "{rule}");
        }
    }

    #[test]
    fn refuses_half_a_target_and_what_is_no_domain() {
        for input in [
            json!({"host": "example.com", "target": "app"}),
            json!({"host": "example.com", "to": "web"}),
            json!({"host": "https://example.com/", "target": "app", "to": "web"}),
            json!({"host": "example"}),
        ] {
            let args: AddDomain = parse(input.clone()).unwrap();
            assert!(write_body(&args).is_err(), "{input}");
        }
    }

    /// The domains the panel's tests put to the panel too, each with the step both must give.
    fn read_states() -> Vec<(State, Value)> {
        let shared = read_shared();
        shared
            .states
            .into_iter()
            .map(|state| {
                let mut domain = shared.domain.clone();
                for (key, value) in &state.domain {
                    domain[key] = value.clone();
                }
                (state, domain)
            })
            .collect()
    }

    fn find_state(name: &str) -> Value {
        let mut states = read_states().into_iter();
        states.find(|(state, _)| state.name == name).unwrap().1
    }

    #[test]
    fn gives_the_step_the_panel_gives() {
        let states = read_states();
        assert!(states.len() > 30);
        for (state, domain) in states {
            let (step, words) = describe_next(&domain);
            assert_eq!(step, state.step, "{}: {words}", state.name);
            assert!(!words.is_empty() && !words.contains("null"), "{words}");
        }
    }

    #[test]
    fn only_a_domain_that_is_done_reads_as_done() {
        for (state, domain) in read_states() {
            let (_, words) = describe_next(&domain);
            assert_eq!(
                words.contains("Nothing to do"),
                state.step == Step::Done,
                "{}: {words}",
                state.name
            );
        }
    }

    #[test]
    fn whoever_leaves_copies_every_record_before_the_nameservers_change() {
        for name in ["leaving", "leaving while its zone is made"] {
            let (_, words) = describe_next(&find_state(name));
            let copies = words.find("copies every record").unwrap();
            let adds = words.find("each record in `ownRecords`").unwrap();
            assert!(copies < adds, "{words}");
            assert!(adds < words.find("set the nameservers").unwrap(), "{words}");
            assert!(words.contains("mail"), "{words}");
        }
    }

    #[test]
    fn whoever_comes_hears_of_the_mail_first_and_never_changes_nameservers_that_are_not_there() {
        for (state, domain) in read_states() {
            let (step, words) = describe_next(&domain);
            let sets = words.contains(SET_NAMESERVERS);
            if sets {
                assert_eq!(step, Step::Nameservers, "{}", state.name);
                assert!(!domain["nameservers"].is_null(), "{}", state.name);
                assert!(words.contains(MAIL_FIRST), "{}", state.name);
                assert_eq!(
                    words.contains(PROOF_FIRST),
                    domain["proof"]["state"] == "waiting",
                    "{}: {words}",
                    state.name
                );
            }
        }
    }

    #[test]
    fn whoever_has_our_nameservers_already_adds_no_record_there() {
        for name in [
            "with our nameservers before it was added",
            "its DNS is an empty zone here",
        ] {
            let (_, words) = describe_next(&find_state(name));
            let sets = words.find("set the nameservers of that company").unwrap();
            assert!(sets < words.find("add the TXT record").unwrap(), "{words}");
            assert!(!words.contains(SET_NAMESERVERS), "{words}");
        }
        let (_, words) = describe_next(&find_state("losing its record to our nameservers"));
        assert!(
            words.contains("set the nameservers they had before"),
            "{words}"
        );
    }

    #[test]
    fn a_domain_somebody_else_has_asks_for_no_record() {
        for (state, domain) in read_states() {
            let problem = &domain["proof"]["problem"];
            if problem == "taken" || problem == "inside_ours" {
                let (_, words) = describe_next(&domain);
                assert!(!words.contains(ADD_RECORDS), "{}: {words}", state.name);
                assert!(!words.contains(SET_NAMESERVERS), "{}: {words}", state.name);
            }
        }
    }

    #[test]
    fn a_lost_proof_says_until_when_it_works() {
        let (_, words) = describe_next(&find_state("losing its record"));
        assert!(words.contains("until 2026-12-31T10:00:00.000Z"), "{words}");
        let (_, words) = describe_next(&find_state("another value in its record"));
        assert!(words.contains("copy the value again"), "{words}");
    }

    #[test]
    fn whoever_has_a_site_today_hears_of_records_first() {
        let mut domain = find_state("other nameservers");
        let (_, words) = describe_next(&domain);
        assert!(words.contains("with records first"), "{words}");
        domain["addresses"] = json!([]);
        let (_, words) = describe_next(&domain);
        assert!(!words.contains("with records first"), "{words}");
        // One that moves serves all along.
        let (_, words) = describe_next(&find_state("moving, with other nameservers still"));
        assert!(!words.contains("with records first"), "{words}");
    }

    #[test]
    fn a_domain_that_moves_works_as_before_and_hears_what_is_left() {
        let (_, words) = describe_next(&find_state("moving, one old nameserver left"));
        assert!(words.starts_with("It works as before."), "{words}");
        assert!(words.contains("only one of these nameservers"), "{words}");
    }

    #[test]
    fn with_dnssec_on_nobody_changes_nameservers_that_are_ours_or_hears_that_all_is_well() {
        let sealed: Vec<_> = read_states()
            .into_iter()
            .filter(|(_, domain)| is_sealed(domain))
            .collect();
        assert_eq!(sealed.len(), 4);
        for (state, domain) in sealed {
            let (_, words) = describe_next(&domain);
            assert!(
                words.contains("turns it off there"),
                "{}: {words}",
                state.name
            );
            assert!(!words.contains(SET_NAMESERVERS), "{}: {words}", state.name);
            assert!(!words.contains("as before"), "{}: {words}", state.name);
        }
    }

    #[test]
    fn a_stopped_domain_names_the_apps_that_have_to_take_it_again() {
        let (_, words) = describe_next(&find_state("stopped, and in an app's settings"));
        assert!(
            words.contains("out of the settings of each app in `apps`"),
            "{words}"
        );
        let (_, words) = describe_next(&find_state("stopped without its record"));
        assert!(!words.contains("`apps`"), "{words}");
    }

    #[test]
    fn a_removal_says_what_stops_and_what_comes_after() {
        for (name, words) in [
            ("works with our nameservers", "sets other nameservers"),
            ("leaving", "sets other nameservers"),
            ("works", "remove its records"),
        ] {
            let after = describe_removed(Some(&find_state(name)), "example.com");
            assert!(after.contains(words), "{name}: {after}");
        }
        let after = describe_removed(None, "www.example.com");
        assert!(after.contains("the other addresses stay"), "{after}");
    }
}
