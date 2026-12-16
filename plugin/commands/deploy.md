---
description: Check that this repo deploys to RemixCloud, then take a change to a pull request
argument-hint: "[the change you want, optional]"
---

Take a change to RemixCloud through this repo. Follow the `deploy-from-git`
skill, and the rules in the `remixcloud` skill.

The change: $ARGUMENTS

1. Call `deploy_status`. If no repo is connected, give the person the link
   from `connect_repo` and stop until they say it is done. If this checkout
   is not the connected repo, or not on a branch that leads to the connected
   branch, say so and stop.
2. Check the deploy folder: one app per file, `<kind>-<name>.yaml`, the label
   `remixcloud.com/source: repo`, no plain secrets (the `secrets` skill). Note
   any problem.
3. If no change was given, report what the folder holds against `list_apps`
   (apps only in the folder, only in the tenant, or different) and ask what
   to change.
4. For the change: call `plan_app` for each app it creates or resizes, and
   show the person the monthly price. Wait for a yes.
5. Write the files with `write_app_file`, on a new branch. Commit, push the
   branch and open a pull request into the connected branch. Its description
   says what changes and the price, in plain words. A removed file deletes
   that app and its data: ask the person to type the app's name before you
   remove one.
6. Give the person the pull request link and tell them the change goes live
   when they merge it. After the merge, check `deploy_status` and `get_app`
   until it is applied and Ready.
