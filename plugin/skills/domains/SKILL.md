---
name: domains
description: Connect a domain the person owns (like shop.example.com or example.com) to their RemixCloud apps, servers, sites or cluster, or send its visitors on to another address. Covers add_domain, RemixCloud's nameservers or records at the person's DNS, the proof that the domain is theirs, their mail records, waiting for it, and explaining each step to someone who has never touched DNS. Use when the person wants their own web address, asks about DNS records or nameservers, wants to move a domain, or a domain does not work.
---

# Domains

Every project has a free address under `remixcloud.net`. A domain the person
owns, such as `example.com`, can open their apps too. RemixCloud secures it
with https and renews that by itself. The domain stays registered where the
person bought it, and connecting it costs nothing.

## 1. Find out what they have

Ask, in plain words:

- Which address do they want: the whole domain (`example.com`), one name
  inside it (`shop.example.com`), or both (`example.com` and
  `www.example.com`)?
- What should people see there: a site or an app, a server and its port,
  their cluster, or another address that visitors go on to?
- Where did they buy the domain? If they do not know, ask whom they pay for
  it each year.
- **Do they get mail at the domain?** This decides how careful the next step
  has to be.

Call `list_domains` first. If the domain is there already, go to step 4.

## 2. Pick a way to connect

| Way | Pick it when | The person does |
|---|---|---|
| `nameservers` | They want us to take care of the DNS, or do not know what DNS is. A whole domain only, such as `example.com` | Sets the nameservers from the domain's page once, where they bought the domain |
| `records` | They know their DNS and want to keep it, or connect only a name inside a domain | Adds a TXT record as proof, and one record for each address |

Suggest `nameservers` to people who are not technical and own the whole
domain. With mail at the domain, say this before they decide: RemixCloud then
runs every record of the domain, so the mail records have to come along, or
mail stops arriving. The panel's form for a new domain finds the usual ones
and copies them, which you cannot do. So for a domain with mail that goes to
our nameservers, send them there: the domain list in the panel, "Add a
domain". Then go on with `list_domains`.

**Do people open a site at the domain today?** Then connect it with `records`
first, and change to our nameservers on its page in the panel once the site
works here. It stays up all along that way. With new nameservers alone, some
people cannot open it for up to two days, since others keep a copy of the old
nameservers that long.

## 3. Add the domain

Call `add_domain` (`remix domains add <host>`):

- `host`: the domain or the name inside it. A name under a domain that is
  there already, such as `www.example.com`, becomes an address of it and
  needs no new proof.
- `target` and `to`: `app` for a static site or a container server, `server`
  with its `port` for a virtual server, `cluster`, or `redirect` with the
  address visitors go on to. They keep the path they asked for. Leave both
  out for a domain that only needs DNS records, for example for mail.
- `way`: from step 2. Without it, the domain connects with records.

People often want `www` too. Add it as a second call: a redirect from
`www.example.com` to `example.com`.

## 4. Give one step at a time

Each domain in an answer has `next`, the one thing to do now, and `link`, its
page in the panel. Follow `next`. Use the names and values from the answer,
and never invent a record or a nameserver.

**With our nameservers**, wait until `nameservers` holds the names. That
takes about a minute after the domain is added. A person who changes them
earlier takes their domain offline. Then:

> Sign in where you bought the domain and open its settings. Look for
> "DNSSEC". If it is on, turn it off, and come back a day later for the rest.
> Then find "Nameservers", and choose custom ones if it asks. Remove every
> nameserver that is there and enter the ones from your domain's page. Save.

Take the names from `nameservers` in the answer, or send the person to `link`,
and never from memory: they can differ from domain to domain.

DNSSEC is a seal that only fits the old nameservers, and others keep a copy of
it for a day. Changed on the same day, the domain does not open for them.

Until the domain is proven, its DNS here stays empty and `zone` reads `empty`.
The change of the nameservers proves it, within a few minutes. If the domain
gets mail, that gap is too long. Then the TXT record in `ownRecords` comes
first, at the DNS the domain has now, and the nameservers change once
`proof.state` reads `proven`.

A domain that had our nameservers before it was added has a `zone` that reads
`unproven`. Nobody can tell whose it is. `next` says how the person shows that
it is theirs: with one record at another DNS.

**With records**, `ownRecords` holds what to add. Give one record at a time:

> In your domain's settings, find "DNS" or "DNS records" and add a record.
> Type: CNAME. Name (or Host): `shop`. Value (or Target, Points to):
> `edge.remixcloud.net`. Save it.

- `name` is what most DNS pages want in their name field. Some want the whole
  name, which is `host`. If unsure, ask what the page shows next to the field.
- `ALIAS` is for the whole domain, where DNS allows no CNAME. Some companies
  call it ANAME or "CNAME flattening". Records with `instead` true take its
  place where there is none.
- An old record for the same name (A, AAAA or CNAME) has to go, or visitors
  still land at the old place.
- A proxy in front of the name, such as the orange cloud at Cloudflare, has
  to be off.
- The TXT record at `_remixcloud-challenge` is the proof that the domain is
  theirs. It stays for good. If it goes, the domain works for 7 more days.

If they send a screenshot, check names and values character by character.

## 5. Wait

We look every minute for the first hour, then less often. New records often
show within the hour. New nameservers can take two days until everybody gets
there. Tell the person they can close the chat, and call `list_domains` when
they are back.

If it still waits after a few hours, compare what they set with the answer,
name by name. Typical mistakes: the domain twice in a name
(`shop.example.com.example.com`), a missing TXT record, an old record still
there, one old nameserver left beside the new ones, or nameservers changed at the
wrong company.

## DNS records and mail

A domain with our nameservers takes any other record, such as MX, TXT or
CNAME. No tool changes them: the person does it at `link`, under "DNS
records". Under "Mail" there, the page has the records of common mail
companies ready to fill in. RemixCloud sends no mail and has no mailboxes.

## Change or remove

- **What an address opens, or how a domain connects:** the person changes it
  at `link`, without a gap.
- **Leave our nameservers:** the person chooses their DNS at `link`, and
  `next` then says the order. They copy every record under "DNS records" to
  the new DNS first, and change the nameservers last. Whatever is missing
  there stops when the nameservers change, mail too.
- **Remove:** `remove_domain` (`remix domains remove <host> --confirm <host>`)
  takes a domain with its addresses, or one address. Tell the person what
  stops, and ask them to type the name to confirm. With our nameservers its
  mail stops too, so they change the nameservers at the company where they
  bought the domain first.
