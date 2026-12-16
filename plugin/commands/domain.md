---
description: Attach your own domain to RemixCloud and get the DNS records to set
argument-hint: "<domain, like shop.example.com>"
---

Attach this domain to the person's RemixCloud tenant: $ARGUMENTS

Follow the `domains` skill.

1. If no domain is given, ask for it. Ask where they bought it and whether it
   already carries their email.
2. Call `list_domains`. If the domain is already there, show its records and
   whether it is proven, and skip to step 4.
3. Call `add_domain` with the domain.
4. Help the person pick a way to connect (a CNAME for a subdomain, an ALIAS
   for the bare domain, or RemixCloud's nameservers), then give them each
   record, one at a time, exactly as the tool answered, in plain words.
5. Tell them RemixCloud checks every 15 minutes and that they can come back
   later. Offer to check with `list_domains` when they are back.
