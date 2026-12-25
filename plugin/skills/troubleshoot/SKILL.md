---
name: troubleshoot
description: Find out why something on RemixCloud is not working and what to do next. Covers an app that is not Ready, a deploy from git that did not apply, a change refused for the quota or a limit, a server that is stuck or needs a restart, a domain that is not proven, and when to write to RemixCloud support. Use when the person says something is down, broken, slow, stuck, refused or "not working" on RemixCloud.
---

# Troubleshoot

Work from what the tools say, not from guesses. Tell the person what you see
in plain words as you go, and never print a secret value while you look.

## Start here

1. `list_apps`: which apps are not Ready?
2. `get_app <kind>/<name>` for each: read its **conditions**. Each has a
   status and a message in words. The message usually says what is wrong.
3. If the app came from the repo, `deploy_status`: did the last commit
   deploy, or is there an error?

## An app is not Ready

| What you see | What it means | What to do |
|---|---|---|
| A new app, created minutes ago | It is still starting. A database or a disk can take a few minutes; a disk copies its image first | Wait, then check again. Tell the person it is on its way |
| A disk whose `WorkloadsReady` condition is False, with a message about an import or a download | The disk is still filling from its image, or its image address (`source.http`) is wrong | If the message names an error such as "not found", the address is wrong. A disk's source cannot change: make a new disk with the right address, and delete the wrong one with the person's yes |
| A condition that names a setting as invalid | RemixCloud refused a setting | Fix the setting. Run `plan_app` first: it shows the same refusal without changing anything |
| A message saying a field is immutable | Some settings are fixed when the app is made, such as a disk's source | Keep the old value, or make a new app and move the data |
| A server that is Ready but does not answer | The software inside the server, its firewall, or a port not listed in `externalPorts` | Check `externalPorts` in `get_app`. Inside the server is the person's own software; help them read its logs over SSH |
| It was Ready and stopped being Ready | Something changed or failed | Check `deploy_status` and the recent commits for a change. If nothing changed on their side, write to support |

## A deploy from git did not apply

Call `deploy_status`:

- **The last deployed commit is older than their push.** Check that the push
  went to the connected branch and that the files are in the connected
  folder. A deploy usually follows within a minute or two.
- **`state` is `failed`.** `subject` names the file or the app, and `problem`
  says what is wrong with it:

  | `problem` | What to do |
  |---|---|
  | `bad_file` | A typo in the YAML, or no `apiVersion`, `kind` or `metadata.name`. Fix the file |
  | `duplicate_app` | Another file has an app of the same kind and name. Keep one |
  | `unknown_kind` | `kind` or `apiVersion` is misspelled. `list_kinds` has the right ones |
  | `bad_app` | RemixCloud refuses a setting. Run `plan_app` with that file's settings to see why |
  | `app_refused` | This is not something a repo can deploy here, such as a plain Kubernetes Deployment. Take it out |
  | `decrypt_failed` | A value was encrypted with another key. The person encrypts it again with `encryptionKey` |
  | `folder_empty` | No app file is in the folder. RemixCloud deleted the apps whose files a push took out, and their data. Pushing the files again makes the apps anew, without that data |
  | `folder_missing`, `branch_missing` | The connected folder or branch is not what the repo has. What ran keeps running. Push it there, or an admin changes it in the panel |
  | `no_access` | RemixCloud may not read the repo any more: the App on GitHub lost it, was suspended, or the repo has a new name. The person checks the App on GitHub, or connects the repo again |
  | `read_failed`, `apply_failed` | RemixCloud tries again by itself. If it stays for ten minutes, write to support |
  | `platform` | This is RemixCloud's to fix. Nothing to change in the repo |

- **`state` is `unknown`.** RemixCloud cannot tell right now. Apps keep
  running. Look at the apps themselves with `list_apps`, and try again later.
- **There is no connection.** RemixCloud's access was removed on GitHub (the
  RemixCloud GitHub App was uninstalled or lost the repo), or somebody
  disconnected it. Apps keep running, and the encryption key stays the same.
  Give the person the link from `connect_repo` to connect it again.

Fix the file in a new commit or pull request. Never force-push to undo.

## A change is refused for the quota or a limit

`plan_app` says when the tenant's quota or a limit would be passed. `usage`
shows the month so far against the limits. Offer the person:

- a smaller size;
- removing an app they no longer need (typed delete, with their yes);
- a higher limit: an admin of their organization asks support.

## A server needs a restart

A change that needs a restart, such as a new size, restarts the server by
itself when it applies. If a server hangs, or the person asks:

1. Tell them it will be offline for a short while, and ask.
2. `power_server restart <name>`.
3. `get_app` until it is Ready again.

If a stopped server should run, `power_server start <name>`. A repo server
whose file says `runStrategy: Halted` stays off until the file changes.

## A domain does not work

See the `domains` skill. In short: `list_domains` says in `next` what is
missing. Compare the records or nameservers in the answer with what the person
set, name by name. A domain whose proof is gone works for 7 more days.

## Rights

A refusal that says the person may not do something means their role does
not allow it. `whoami` shows the role and `list_people` shows the admins of
their organization, who can change roles.

## When to write to support

Write to **hello@remixcloud.com** (any day; the first reply comes within
one business day) when:

- an app stays not Ready and its conditions point to nothing the person
  controls;
- an app was Ready and broke with no change on their side;
- a deploy keeps failing with an error you cannot trace to a file;
- they need data back from a backup, or a higher limit;
- anything about a bill looks wrong.

Help the person write the email: their organization, the app's kind and
name, what they expected, what happened and when, and the condition messages
from `get_app`. Never put a password, token or key in the email.
