---
description: Connect a domain of yours to RemixCloud, one step at a time
argument-hint: "<domain, like shop.example.com>"
---

Connect this domain to the person's apps on RemixCloud: $ARGUMENTS

Follow the `domains` skill.

1. If no domain is given, ask for it.
2. Call `list_domains`. If the domain is already there, go to step 5.
3. Ask what people should see at it, where the person bought it, and whether
   they get mail at it.
4. Suggest a way to connect and call `add_domain`. If the domain has mail and
   goes to RemixCloud's nameservers, let the person add it in the panel
   instead, since the form there copies their mail records.
5. Follow `next` in the answer: give one step at a time, in plain words, with
   the exact names and values.
6. Tell them they can close the chat, and that you look again with
   `list_domains` when they are back.
