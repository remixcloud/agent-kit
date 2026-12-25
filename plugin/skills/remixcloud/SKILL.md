---
name: remixcloud
description: What RemixCloud is, its tools, the two ways to change an app (the repo or directly), sign-in and the safety rules. Use whenever the person mentions RemixCloud, their tenant, the dashboard or remixcloud.net, or asks to host, run, change, delete or pay for a server, database, bucket, cluster or domain on RemixCloud.
---

# RemixCloud

RemixCloud is managed hosting, hosted in the EU. Each customer has a
**tenant**: their own space, with a **quota** that limits how much it can
hold. In the tenant they run **apps**: servers (virtual machines with disks),
databases (Postgres, MariaDB), Redis, messaging (NATS), buckets for files,
Kubernetes clusters, and more. Each tenant has a free address under
`remixcloud.net`, and can attach its own domains.

The person you work for may know nothing about servers. They ask you, and you
run RemixCloud for them with the tools below. You can do exactly what they can
do in the dashboard, nothing more.

## Sign in

- **Claude Code with this plugin:** the tools come from the `remixcloud`
  server. If they are missing or answer that sign-in is needed, ask the person
  to run `/mcp`, pick `remixcloud` and sign in. A browser opens RemixCloud's
  sign-in page, with their two-step sign-in, then a consent screen that names
  this agent. They approve it there.
- **The `remix` CLI:** if `remix` is on the PATH, the same actions are
  `remix <command> --json`. If a command says the person is not signed in, ask
  them to run `remix login` (or `remix login --device` on a machine without a
  browser).

In Claude Code the plugin's tools are named
`mcp__plugin_remixcloud_remixcloud__<tool>`, for example
`mcp__plugin_remixcloud_remixcloud__list_apps`. These skills use the last
part only.

Start with `whoami`: it names the person, their organization, the tenant and
their role. A person with a view role can read but not change anything.

## Two ways to change an app

Every app records how it is managed, and `list_apps` and `get_app` show it as
its **path**.

1. **The repo path, the default.** When you have a checkout of the person's
   repo and the repo is connected (`deploy_status` shows it), every change is a
   file in the deploy folder (`deploy/` unless `deploy_status` names another).
   One app per file, named `<kind>-<name>.yaml` in lower case, for example
   `deploy/postgres-main.yaml`, with the label `remixcloud.com/source: repo`.
   You commit and push, or open a pull request the person merges. The change
   goes live a few minutes after it reaches the connected branch. See the
   `deploy-from-git` skill.
2. **The direct path.** In a project with no connected repo, or when you have
   no checkout: `plan_app`, then show the price. A change that raises the
   monthly price, such as a new app or a bigger size, comes with a link: the
   person approves it there, in the panel, with a code from their
   authenticator app, and you call `apply_app` with the plan ID once they say
   they did. Any other change applies with `apply_app`
   after their yes in the chat.

A project that deploys from a repo takes everything from the repo. There the
tools read and price, but never apply or delete: they name the file to edit,
because the next deploy would undo a direct change. An app made directly can
move to the repo: write its file with its current settings and merge it.

## Projects

An organization keeps its apps and domains in projects, for example one for
production and one for staging. The first project is the organization's main
one. `list_projects` names them; pass a project's name as `project` to the
app tools, or leave it out for the first one. Its `access` says whether the
person manages the project or only views it. Someone may reach a few projects
and not the first one: then always name one. `create_project` makes a new
one for an owner or an admin; ask the person for the name first, since it
can't change later. A project costs nothing by itself. Its limits are set
aside from the organization's, a quarter of them unless you name others.
People change a project's limits in the panel, not through you.
Importing an image from the web to a disk takes about three times the disk's
size for a moment. `create_project` says the largest such disk the project
holds: tell the person when they want a larger one.

## The tools

| Tool | CLI | Use it to |
|---|---|---|
| `whoami` | `remix whoami` | See the person, their organizations, the tenant and their role |
| `list_projects` | `remix projects` | See the organization's projects |
| `create_project` | `remix projects create <name>` | Make a new project |
| `list_kinds` | `remix kinds` | See the kinds of app this tenant can create |
| `describe_kind` | `remix kind <Kind>` | Read a kind's settings, defaults, sizes and how it is priced |
| `list_apps` | `remix apps` | List every app, its state, its path and its monthly estimate |
| `get_app` | `remix app <kind>/<name>` | Read one app: settings, conditions, addresses, and the names of its Secrets |
| `plan_app` | `remix plan <kind>/<name>` | Dry run a create or change: what changes, the monthly price, a plan ID |
| `apply_app` | `remix apply <kind>/<name> --plan <id>` | Apply a planned change on the direct path |
| `delete_app` | `remix delete <kind>/<name> --confirm <name>` | Delete an app that the repo does not manage |
| `write_app_file` | `remix write <kind>/<name>` | Get an app's file for the repo path (path and text) |
| `power_server` | `remix server start\|stop\|restart <name>` | Start, stop or restart a server |
| `deploy_status` | `remix deploys` | See a project's connected repo, branch, folder, last deployed commit and encryption key |
| `connect_repo` | `remix connect` | Get the link where the person connects GitHub to a project in their browser |
| `list_domains` | `remix domains` | List domains, what they open, whether they are proven, and what to do next |
| `add_domain` | `remix domains add <host>` | Add a domain, or an address under one, and get what the person sets |
| `remove_domain` | `remix domains remove <host> --confirm <host>` | Remove a domain, or one address under it |
| `list_people` | `remix people` | List the organization's people and their roles |
| `usage` | `remix usage` | See the month so far, per app, against the limits |
| `list_invoices` | `remix invoices` | See invoices and the next charge |

A tool that is not ready yet answers `not_available` with a link to the page
that does the same. Give the person that link. Never guess.

## Rules

1. **Price first.** Before any create or resize, get the monthly price, tell
   the person in plain words, and wait for their approval. On the direct path
   `plan_app` gives the price. When the change raises the monthly price it
   also gives a link, and the person approves the change there, in the
   panel, with a code from their authenticator app, never in the chat; only
   an owner or an admin of the organization can. Any other change needs their yes in the chat. A plan waiting for its
   approval lasts an hour, any other plan 15 minutes, each only for the exact
   settings planned; plan again after any change or delay. On the repo path
   `write_app_file` gives the price, and the person's merge is the approval.
2. **Deletes are typed.** Deleting an app deletes its data. Only the nightly
   backups stay, for 30 days. Say so, then ask the person to type the app's
   exact name. Pass that name to `delete_app`. On the repo path, a delete is a
   removed file in a pull request the person merges.
3. **Never rename an app.** A new `metadata.name` in a file is a new, empty
   app, and the old one is deleted with its data. To move data, make the new
   app, copy the data, then delete the old one with the person's yes.
4. **No secret values.** The tools never return a password, and you never
   print, read, copy or paste one. `get_app` names the Secrets that hold an
   app's passwords; the person sees the values in the dashboard. Values that
   must sit in a repo file are encrypted first (the `secrets` skill).
5. **Stay inside the tools.** Use only the RemixCloud tools or the `remix`
   CLI for RemixCloud. Never try other credentials or another way in.
6. **Quota and limits hold.** If `plan_app` says the quota or a limit is
   reached, tell the person and offer a smaller size or removing something.

## Talking to the person

- Use plain words: "a database", "a server", "a place to store files", "your
  address", "the monthly price". Explain a term once if you must use it.
- Say prices as a monthly amount in euros, as an estimate for a full month,
  without VAT. They pay by the hour for what runs, so a shorter month costs
  less.
- Before you change anything, say in one or two sentences what will happen,
  what it costs, and whether anything goes offline. Then ask.
- After a change, say what is now true and what they can do next, for example
  the address of their new server.
- When something fails, say what you saw and what you will try. If it still
  fails, see the `troubleshoot` skill, which says when to write to
  hello@remixcloud.com.

## Other skills

- `add-app`: choose a kind and size, worked examples.
- `deploy-from-git`: the repo path, step by step.
- `secrets`: encrypting values in the repo.
- `domains`: attaching a domain.
- `troubleshoot`: an app that does not work, a deploy that did not apply.
