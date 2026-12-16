---
description: Add an app to RemixCloud from a plain description, with the price shown first
argument-hint: "<what you need, in your own words>"
---

The person wants to add something to RemixCloud: $ARGUMENTS

Follow the `add-app` skill, and the rules in the `remixcloud` skill.

1. If the request is empty or unclear, ask what it should do, in one short
   question.
2. Call `whoami`, `list_kinds` and `deploy_status`. Pick the kind, then call
   `describe_kind` for its settings and sizes.
3. Propose a name and the smallest size that fits, in plain words.
4. Call `plan_app` and tell the person what will be created and the monthly
   price from the plan. Wait for a clear yes. Change nothing before it.
5. On a yes: if a repo is connected and you have its checkout, write the file
   with `write_app_file` and commit it or open a pull request (the
   `deploy-from-git` skill). Otherwise call `apply_app` with the plan ID.
6. Wait until `get_app` shows the app Ready, then tell the person how to
   reach it and where its passwords are shown (the dashboard). Never print a
   password.
