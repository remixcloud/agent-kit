---
description: Summarise your RemixCloud tenant in plain words, with apps, deploys, domains and the month so far
argument-hint: "[app name, optional]"
---

Give the person a short status of their RemixCloud tenant. Use the
`remixcloud` skill for the tools and the rules.

Focus: $ARGUMENTS (if empty, cover the whole tenant).

1. Call `whoami`, then, independently, `list_apps`, `deploy_status`,
   `list_domains` and `usage`. If a tool answers `not_available`, note the
   link it gives and move on.
2. If a focus is given, also call `get_app` for the matching app.
3. Reply in plain words, short, in this order:
   - **Apps:** how many, and any that are not Ready, with the reason from
     their conditions in one line each. Name each app by what it is ("the
     database main", "the server web").
   - **Deploys:** the connected repo and branch, the last deployed commit, and
     any error. Say "not connected" if there is none.
   - **Domains:** each domain and whether it works. For one that does not, its
     `next` in one line.
   - **This month so far:** the amount in euros, without VAT, and anything
     close to a limit.
4. End with at most two suggested next steps, only if something needs
   attention. Change nothing.
