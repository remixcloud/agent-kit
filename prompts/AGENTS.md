<!-- remixcloud:start -->
## RemixCloud

This repo deploys to RemixCloud, managed hosting hosted in the EU. Our tenant
runs apps (servers, databases, buckets and more) that are defined by the
files in the deploy folder. Merging to the connected branch makes a change
live within a few minutes.

### How to reach RemixCloud

- If the RemixCloud tools are connected (MCP server
  `https://mcp.remixcloud.com/mcp`, or `remix mcp`), use them.
- Otherwise use the `remix` CLI, which prints JSON: `remix <command> --json`.
  If it says we are not signed in, ask me to run `remix login`.

| Need | Tool | CLI |
|---|---|---|
| Who I am, the tenant, my role | `whoami` | `remix whoami` |
| My projects | `list_projects` | `remix projects` |
| Kinds of app, and one kind's settings and sizes | `list_kinds`, `describe_kind` | `remix kinds`, `remix kind <Kind>` |
| Apps, and one app's state, addresses and Secret names | `list_apps`, `get_app` | `remix apps`, `remix app <kind>/<name>` |
| Price and dry run of a create or change | `plan_app` | `remix plan <kind>/<name>` |
| Apply a planned change (direct path only) | `apply_app` | `remix apply <kind>/<name> --plan <id>` |
| Delete an app the repo does not manage | `delete_app` | `remix delete <kind>/<name> --confirm <name>` |
| Write an app's file for this repo | `write_app_file` | `remix write <kind>/<name>` |
| Start, stop or restart a server | `power_server` | `remix server start\|stop\|restart <name>` |
| Connected repo, branch, folder, last deploy, encryption key | `deploy_status` | `remix deploys` |
| Domains and their records | `list_domains`, `add_domain`, `remove_domain` | `remix domains`, `remix domains add <host>`, `remix domains remove <host> --confirm <host>` |
| People, usage, invoices | `list_people`, `usage`, `list_invoices` | `remix people`, `remix usage`, `remix invoices` |

### The deploy folder

- The folder is `deploy/` unless `deploy_status` names another.
- One app per file, named `<kind>-<name>.yaml` in lower case, for example
  `deploy/postgres-main.yaml` or `deploy/vminstance-web.yaml`.
- Each file is an app with `apiVersion: apps.cozystack.io/v1alpha1`, its
  `kind`, `metadata.name`, the label `remixcloud.com/source: repo` and its
  `spec`. No `metadata.namespace`.
- Get a file's text from `write_app_file` and edit only the settings.
- Every file in the folder is applied. Keep anything else out of it.

### Rules

1. **Change apps through this repo.** An app with the path `repo` changes only
   through its file. Never change it with `apply_app`; the next deploy would
   undo it. Apps the repo does not manage use `plan_app` then `apply_app`.
2. **Price first.** Before adding or resizing an app, tell me the monthly
   price and wait for my yes: `write_app_file` gives it for a file in this
   repo. Put the price in the pull request; my merge is my approval. For an
   app the repo does not manage, `plan_app` gives the price, and a change
   that raises it comes with a link where I approve it in the panel before
   you call `apply_app`.
3. **Deletes are typed.** Removing a file deletes that app and its data when
   merged; only the nightly backups stay, for 30 days. Tell me, and ask me to
   type the app's name before you remove its file.
4. **Never rename an app.** A changed `metadata.name` deletes the old app with
   its data and makes a new empty one.
5. **No secret values.** Never print, read, paste or commit a password, token
   or private key. RemixCloud's passwords stay in the dashboard, and apps
   read them from Secrets by name. A value I must bring goes in with a
   placeholder; I fill it in and encrypt it with
   `sops -e -i <file>`, using the `.sops.yaml` rule for the deploy folder and
   the encryption key from `deploy_status`. Check that the file holds
   `ENC[` and a `sops:` block before committing.
6. **Pull requests by default.** Open a pull request into the connected
   branch, never force-push it.
7. **Check the deploy.** After a merge, check `deploy_status` until the last
   deployed commit is the new one, then `get_app` until each changed app is
   Ready. Tell me what is live and where.

Explain things to me in plain words. If something is stuck and the tools show
nothing I can change, help me write to hello@remixcloud.com, without any
secret in the email.
<!-- remixcloud:end -->
