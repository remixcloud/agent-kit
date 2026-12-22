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
4. Tell the person what will be created and the monthly price. If a repo is
   connected and you have its checkout, `write_app_file` gives the price:
   wait for a clear yes, then commit the file or open a pull request (the
   `deploy-from-git` skill). Otherwise call `plan_app`: a new app raises the
   bill, so give the person the link it returns, where they approve the app
   in the panel with a code from their authenticator app. Change nothing before that.
5. On the direct path, once the person says they approved it, call
   `apply_app` with the plan ID.
6. Wait until `get_app` shows the app Ready, then tell the person how to
   reach it and where its passwords are shown (the dashboard). Never print a
   password.
