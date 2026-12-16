---
name: domains
description: Attach the person's own domain (like shop.example.com or example.com) to their RemixCloud apps, site or cluster. Covers add_domain, the DNS records for each way to connect (a CNAME, an ALIAS at the bare domain, or RemixCloud's nameservers), the ownership proof, waiting for it, and explaining each step to someone who has never touched DNS. Use when the person wants their own web address, asks about DNS records, or a domain does not work yet.
---

# Domains

Every tenant already has a free address under `remixcloud.net`. A domain the
person owns, such as `example.com`, can point at their apps too. HTTPS
certificates come by themselves once the domain is proven and points at
RemixCloud.

## 1. Find out what they have

Ask, in plain words:

- Which address do they want: the bare domain (`example.com`), a subdomain
  (`shop.example.com`), or both (`example.com` and `www.example.com`)?
- Where did they buy the domain, and who runs its DNS today? Often it is the
  same company. If they do not know, ask them to look at where they pay for
  the domain each year.
- Does the domain already carry their email? If so, take care with way 3
  below.

## 2. Add the domain

Call `add_domain` (`remix domains add <host>`) for each host, for example
`shop.example.com`. It answers the records to set and where the domain
points. Call `list_domains` (`remix domains`) any time to see the records
again and whether each domain is proven.

The place a domain points is its **target**:

- an app or a site of the person: `edge.remixcloud.net`;
- a cluster of their own on its own balancer: the cluster's own name,
  `<cluster>.<customer>.remixcloud.net`, as the tool gives it.

Use the exact names and values the tool answers. Never invent a record.

## 3. Pick a way to connect

| Way | When | The person sets, at their DNS |
|---|---|---|
| 1. CNAME | A subdomain like `shop.example.com` | A CNAME from the subdomain to the target's name, and the ownership TXT record |
| 2. Bare domain | `example.com` itself, at their own DNS | An `ALIAS`, `ANAME` or "flattened CNAME" from `example.com` to the target's name, and the ownership TXT record. If their DNS offers none of those, `add_domain` may give A and AAAA records for an app or site; a cluster on its own balancer then needs way 3 |
| 3. Our nameservers | They do not want to manage DNS, or their DNS cannot do way 2 | At the place they bought the domain, replace the nameservers with `ns1.remixcloud.com` and `ns2.remixcloud.com`. RemixCloud then runs the domain's DNS |

**The ownership proof** for ways 1 and 2 is a TXT record named
`_remixcloud-challenge.<domain>` with the value `add_domain` gives. It stays
in place for good: RemixCloud checks it again every day, and a domain whose
proof is gone for 7 days is dropped. For way 3, the nameservers are the
proof.

A wildcard such as `*.example.com` is proven by the record of `example.com`.
A wildcard certificate needs way 3.

## Way 3 and email

With RemixCloud's nameservers, every record of the domain lives at
RemixCloud, not just the website's. Before the person switches, their mail
records (MX, and TXT records such as SPF and DKIM) and any site verification
records must be added in RemixCloud's domain page, or their email stops
arriving. Say this before they switch, and give them the link the tool gives
for the domain.

## 4. Walk the person through it

Most people have never edited DNS. Give one record at a time, in their words:

> In your domain's settings, find "DNS" or "DNS records" and add a record:
> Type: CNAME. Name (or Host): `shop`. Value (or Points to, Target):
> `edge.remixcloud.net`. Save it.

- Many DNS pages want only the part before the domain in "Name" (`shop`, or
  `@` for the bare domain, or `_remixcloud-challenge.shop` for the proof of
  `shop.example.com`). Some want the whole name. If unsure, ask them to read
  out what the page shows next to "Name".
- If they send a screenshot, check names and values character by character.
- A record they already have for the same name (an old A record or CNAME)
  must be removed, or the new one will not work.

## 5. Wait for the proof

RemixCloud checks every 15 minutes, against two public DNS resolvers. DNS
changes usually show within minutes, sometimes a few hours. Call
`list_domains` to see whether the domain is proven. Tell the person they can
close the chat; nothing on their side needs to stay open.

If it stays unproven after a few hours, compare the records they set with
`list_domains` again, name by name. Typical mistakes: the domain typed twice
(`shop.example.com.example.com`), a missing TXT record, an old record still
in place, or nameservers changed at the wrong company.

## Removing a domain

`remove_domain` (`remix domains remove <host> --confirm <host>`) drops the
domain from RemixCloud. Ask the person to type the domain to confirm, and
tell them to remove its records at their DNS afterwards. With way 3, they
point the nameservers back to their DNS company first.
