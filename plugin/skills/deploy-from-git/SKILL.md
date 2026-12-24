---
name: deploy-from-git
description: Deploy RemixCloud apps from the person's git repo. Covers connecting the repo, writing one app file per app in the deploy folder, committing or opening a pull request, checking that the deploy applied, server restarts and updates. Use when you work in a checkout that deploys to RemixCloud, when the repo has a deploy folder with RemixCloud app files, or when the person wants changes to go live from git.
---

# Deploy from git

On the repo path, the person's repo is the truth for their apps. RemixCloud
reads one folder of one branch and applies what it finds to their tenant,
about a minute after each push. Merge, and the change is live.

## 1. Check the connection

Call `deploy_status` (`remix deploys`). Each project has a connection of its
own, so pass `project` (`--project <name>`) for any but the first, here and
in every step below. Its `connection` holds the repo, the branch and the
folder (`deploy` unless they chose another), and `deploy`:

- `state`: `deployed` when the last push runs, `starting` before the first
  deploy, `failed` when the last push does not deploy, `paused` or `waiting`,
  and `unknown` when RemixCloud cannot tell right now;
- `commit`: the commit that runs, also while a later one fails;
- `problem` and `subject`: why it failed, and the file or app it is about.
  The `troubleshoot` skill says what to do about each;
- `encryptionKey`: the project's **encryption key**, for the `secrets` skill.
  It is there a few minutes after the repo is connected.

If no repo is connected, call `connect_repo` (`remix connect`) and give the
person the link. Connecting needs their browser: they choose the repo on
GitHub's own page, then the branch and the folder. RemixCloud asks only to
read the repo's contents. Wait for them to say it is done, then call
`deploy_status` again.

Two projects can deploy from one repo, such as `deploy/` for the first and
`deploy-staging/` for `staging`. Write each app's file in its own project's
folder: pass the folder `deploy_status` names as `folder` to `write_app_file`.

If the checkout in front of you is not the connected repo, or you are on
another branch, say so before you write anything.

## 2. Price the change

For a new app or a resize, the price comes from `write_app_file` in the next
step. It checks the settings with RemixCloud and changes nothing in the
tenant, so it also catches settings RemixCloud would refuse, and a quota that
is too small. Tell the person the monthly price and wait for a yes before you
commit. Don't use `plan_app` on this path: for a change that raises the bill
it asks for an approval in the panel, and here the person's merge is the
approval. See the `add-app` skill for choosing kinds and sizes.

## 3. Write the file

Call `write_app_file` (`remix write <kind>/<name>`) with the same settings.
Through the CLI, or `remix mcp`, it writes the file itself. Through the
remote server, it returns the path and the text, and you write that text to
that path in the checkout. Either way, the file looks like this:

```yaml
# deploy/postgres-main.yaml
apiVersion: apps.cozystack.io/v1alpha1
kind: Postgres
metadata:
  name: main
  labels:
    remixcloud.com/source: repo
spec:
  replicas: 1
  size: 20Gi
```

Rules for files in the deploy folder:

- One app per file, named `<kind>-<name>.yaml` in lower case:
  `postgres-main.yaml`, `vmdisk-web.yaml`, `vminstance-web.yaml`.
- Keep the label `remixcloud.com/source: repo`.
- Leave out `metadata.namespace`. The deploy puts every app in the tenant.
- Start from the text `write_app_file` gives, and edit it only to change
  settings.
- Never change `metadata.name`: that deletes the old app and its data and
  makes a new empty one.
- Never put a password, token or private key in plain text. Use the
  `secrets` skill.
- Every `.yaml` and `.yml` file in the folder and its subfolders is applied
  as it is. Keep notes and drafts elsewhere.
- No `kustomization.yaml`: RemixCloud leaves it out, with its patches and
  overlays, and applies the plain files.

To change an app, edit its file. To delete an app, remove its file. Removing
a file deletes the app and its data when the change is merged; only the
nightly backups stay, for 30 days. Say that plainly and ask the person to
type the app's name before you remove the file.

## 4. Commit, then push or open a pull request

- If the person merges their own changes, or the branch is protected, open a
  pull request into the connected branch. Its description says, in plain
  words, what changes and the monthly price from `write_app_file`. The
  change goes live when they merge it.
- If they asked you to push straight to the connected branch, commit with a
  clear message and push.

Never force-push the connected branch.

## 5. Check the deploy

After the merge or push:

1. Call `deploy_status` until `commit` is the new one, or `state` is
   `failed`. This usually takes a minute or two.
2. Call `get_app` for each app you changed, and wait for it to be Ready. A
   new database or disk can take a few minutes.
3. Tell the person what is live and where to reach it (`get_app` gives the
   addresses).

If the deploy reports an error, or an app stays not Ready, use the
`troubleshoot` skill.

## Restarts and updates

- **Servers restart by themselves** when a change needs it, such as a new
  size. Tell the person the server will be offline for a short while when the
  change applies. `power_server` restarts a server by hand when they ask.
- **A server's running state** comes from its file (`runStrategy`, `Always`
  by default). For a quick start, stop or restart use `power_server`; to keep
  a repo server off, ask the person whether to set `runStrategy: Halted` in
  its file.
- **Updates to the apps RemixCloud runs** (databases, Redis, messaging,
  buckets, clusters) come from RemixCloud. Nothing to do in the repo.
- **A server's operating system** is the person's to update, from inside the
  server. A disk's starting image (`source`) is fixed once the disk exists;
  a newer image means a new disk.
- **Their own container images**, running on their servers or in a cluster
  of their own, are updated where they deploy them, for example a new image
  tag in that cluster's files.

## Moving an app to the repo

An app made directly or in the dashboard can move to the repo. Read it with
`get_app`, write its file with the same settings through `write_app_file`,
and open a pull request. The price `write_app_file` gives should not
change. Once the deploy applies it, its path reads `repo`, and from then on
it changes only through its file.
