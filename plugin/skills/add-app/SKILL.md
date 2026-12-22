---
name: add-app
description: Add a new app to a RemixCloud tenant, such as a Postgres or MariaDB database, a virtual server with its disk, a bucket for files, Redis, NATS messaging or a cluster. Covers choosing the kind and size, showing the monthly price before anything is created, and creating it through the repo or directly. Use when the person wants something new running on RemixCloud.
---

# Add an app

## 1. Understand what the person needs

Ask in plain words if it is not clear: "What should it do? About how many
people use it? Does it need to keep data?" Then map the need to kinds:

| The person says | Kind |
|---|---|
| "a database", "Postgres", "for my app's data" | `Postgres` (or `MariaDB` if their software needs MySQL) |
| "a server", "a VPS", "a machine I can log in to" | `VMDisk` plus `VMInstance` |
| "a place for files, images, backups", "S3" | `Bucket` |
| "a cache", "sessions" | `Redis` |
| "a message queue", "events between my services" | `NATS` |
| "my own Kubernetes", "a cluster" | `Kubernetes` |

Call `list_kinds` to see what this tenant can create; it is the truth, the
table is only a guide. Then `describe_kind <Kind>` for its settings, defaults,
sizes and how it is priced.

## 2. Pick a name and a size

- Names are short, lower case letters, digits and dashes, starting with a
  letter: `main`, `web`, `files`. A name cannot change later.
- Start small. Use a size `describe_kind` lists, and say what it means in
  plain words ("half a processor and 1 GB of memory, 10 GB of storage"). Sizes
  can grow later, and a server restarts by itself to take a new size.
- A database with `replicas: 2` keeps a standby copy that takes over if the
  first fails. It costs about twice as much. Ask whether they want it.

## 3. Show the price, then wait

Check the path with `deploy_status`:

- **The repo is connected and you have its checkout:** call `write_app_file`
  with the kind, the name and the settings. It checks them with RemixCloud,
  gives the monthly price, and writes or returns the file (for example
  `deploy/postgres-main.yaml`).
- **Otherwise:** call `plan_app` with the kind, the name and the settings. A
  new app raises the monthly price, so it also gives a link where the person
  approves the app in the panel.

Tell the person, for example:

> This adds a Postgres database called "main" with half a processor, 1 GB of
> memory and 20 GB of storage. It costs about €X a month, without VAT,
> billed by the hour. To go ahead, approve it here with a code from your
> authenticator app: [the link]

On the repo path, end with "Shall I go ahead?" instead.

Use the exact amount the tool gives. If it reports the quota or a limit is
reached, say so and offer a smaller size or removing something. Do nothing
until they approved it in the panel, or said yes on the repo path.

## 4. Create it

- **The repo path:** commit the file, then push or open a pull request, as
  the `deploy-from-git` skill says. Their merge is the approval.
- **The direct path:** once the person says they approved it, call
  `apply_app` with the same settings and the plan ID. If it answers that
  nobody approved it yet, give them the link again. If the plan expired (an
  hour) or you changed anything, plan again and give them the new link.

## 5. Wait for it, then tell the person

Call `get_app` until the app is Ready. A database or a disk can take a few
minutes. Then tell the person:

- that it is running, and what it costs a month;
- how to reach it: `get_app` gives the addresses;
- where its passwords are: `get_app` names the Secret, and the person sees
  the value in the dashboard. Never print or copy a password yourself.

## Worked examples

[examples.md](examples.md) has complete files for a Postgres database, a
small server with its disk, a bucket, Redis, NATS and MariaDB.
