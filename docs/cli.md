# The `remix` CLI

`remix` runs your RemixCloud apps from a terminal. With no arguments it opens
a live screen for people. Each command also prints JSON, so agents with a
shell can use it, and `remix mcp` serves the same tools to agents that take
a local MCP server.

## Install

1. Open the [releases](https://github.com/remixcloud/agent-kit/releases) of
   `remixcloud/agent-kit`.
2. Download the file for your system: macOS (Apple silicon or Intel), Linux
   (arm64 or x86-64) or Windows.
3. Unpack it and put `remix` (`remix.exe` on Windows) in a folder on your
   PATH, such as `/usr/local/bin` or `~/.local/bin`.

## Sign in

```sh
remix login
```

Your browser opens RemixCloud's sign-in page. Sign in as you always do, with
your two-step sign-in, or skip this if you're signed in to RemixCloud in that
browser already. When the page says "Signed in", close the tab and go back to
your terminal. If the browser does not open, `remix` prints the address to
open yourself. You can sign in only with your RemixCloud account; see
[who can sign in](README.md#who-can-sign-in).

On a machine without a browser, such as a server you reach over SSH:

```sh
remix login --device
```

It prints a code and an address. Open the address on any device, sign in and
enter the code.

Either way, `remix` keeps your sign-in in the system keychain on macOS and
Windows, or in a file only your user can read on Linux, and stays signed in
for weeks. Check who you are with `remix whoami`.

If you downloaded a kubeconfig from the dashboard, `remix login --kubeconfig
<file>` takes your cluster's address and certificate from it.

To sign out on this machine:

```sh
remix logout
```

It ends the sign-in, so it stops working everywhere, and forgets it here.

## Commands

| Command | What it does |
|---|---|
| `remix login` | Signs you in. `--device` for a machine without a browser |
| `remix logout` | Signs you out and forgets the sign-in on this machine |
| `remix whoami` | You, your organizations, the tenant and your role |
| `remix projects` | Your projects, with their addresses and limits. Each holds its own apps; the first is your main project |
| `remix projects create <name>` | Creates a project, for example to keep a staging copy apart from production. `--cpu`, `--memory`, `--disk` and `--cluster` set its limits |
| `remix kinds` | The kinds of app your tenant can create |
| `remix kind <Kind>` | A kind's settings, defaults, sizes and how it is priced, for example `remix kind Postgres`. `--full` adds every setting |
| `remix apps` | Every app, its state, how it is managed and its monthly estimate. `--kind <Kind>` lists one kind |
| `remix app <kind>/<name>` | One app: settings, state, addresses, and the names of its Secrets, never their values |
| `remix plan <kind>/<name>` | A dry run of a create or change: what changes, the monthly price and a plan ID. Nothing is written |
| `remix apply <kind>/<name> --plan <id>` | Applies a planned change |
| `remix delete <kind>/<name> --confirm <name>` | Deletes an app and its data. `--confirm` repeats the app's exact name |
| `remix write <kind>/<name>` | Writes the app's file into your repo's deploy folder. `--folder` for another folder, `--replace` to overwrite |
| `remix server start\|stop\|restart <name>` | Starts, stops or restarts a server |
| `remix deploys` | Your connected repo, branch and folder, the last deployed commit and your encryption key. Each project has its own: `--project <name>` picks one |
| `remix connect` | The link where you connect GitHub in your browser, for your first project or the one `--project <name>` picks |
| `remix domains` | Your domains, what they open, whether they are proven, and what to do next |
| `remix domains add <host> --target app\|server\|cluster\|redirect --to <name>` | Adds a domain, or an address under one, and says what to set. A server needs `--port`. `--way records` or `--way nameservers` picks how you connect it, and `--temporary` is for a redirect that may change. Without `--target` and `--to`, the domain has only DNS records |
| `remix domains remove <host> --confirm <host>` | Removes a domain, or one address under it. `--confirm` repeats the name |
| `remix people` | The people in your organization and their roles |
| `remix usage` | The month so far, per app, against your limits |
| `remix invoices` | Your invoices and the next charge |
| `remix mcp` | Serves the same tools to a local agent |

`<kind>` is not case sensitive: `postgres/main` and `Postgres/main` are the
same app.

These options work with every command:

| Option | What it does |
|---|---|
| `--json` | Prints JSON, as when the output is not a terminal |
| `--tenant <name>` | The tenant to work in, when you reach several |
| `--organization <id>` | The organization to work in, when you belong to several |
| `--project <name>` | The project to work in, from `remix projects`. Leave it out for your first project |

Run any command with `--help` for its options.

### Settings

`remix plan`, `remix apply` and `remix write` take an app's settings from a
YAML or JSON file, from single settings, or both:

```sh
remix plan postgres/main -f main.yaml
remix plan postgres/main --set storage.size=20Gi --set replicas=2
remix plan postgres/main -f main.yaml --set replicas=3
```

- `-f <file>` reads an object of settings. It also takes an app file that
  `remix write` made, and `-f -` reads from standard input.
- `--set path=value` sets one setting. The path is dotted, so
  `storage.size` is `size` inside `storage`. A value that reads as JSON, such
  as `2`, `true`, `null` or `{"a": 1}`, is taken as JSON; anything else, such
  as `20Gi`, is text. Quote a number to keep it text: `--set 'version="16"'`.
- `--set` applies on top of `-f`, in the order given.

For an app that exists, give only what changes. `null` removes a setting.

### Plan, then apply

Every create or resize is planned first:

```sh
remix plan postgres/main --set storage.size=20Gi   # the change, the monthly price and a plan ID
remix apply postgres/main --set storage.size=20Gi --plan <id>
```

Pass `remix apply` the same settings as `remix plan`. It applies only if the
change still matches the plan. A plan ID made by the CLI works only with the
CLI on the same machine.

When the change raises your monthly price, such as a new app or a bigger
size, `remix plan` also prints a link to the panel. Open it, check the
change and its price, and approve it there with a code from your
authenticator app; an owner or an admin of your organization approves. `remix apply` applies the change only after that
approval, within the hour, and only once. You apply any other change with
its plan ID within 15 minutes.

These checks happen on your computer, with your own sign-in. An agent that
can run commands there holds that sign-in too, so it could change your apps
without them. We can hold an agent to the approval only when it connects
through the RemixCloud MCP server.

In a terminal, `remix apply` without `--plan` plans the change and shows the
price. For a change that raises your bill, it prints the link and waits until
you approve the change in the panel and press Enter. For any other change,
it asks `Apply? [y/N]`. When it cannot ask, for example in a script, it stops
and tells you to run `remix plan` first.

`remix delete` and `remix domains remove` ask you to type the name in a
terminal when you leave out `--confirm`.

An app that your repo manages is not changed this way. `remix plan` shows
the price of the change and the file to edit, and `remix apply` and
`remix delete` refuse. Change the file (`remix write` writes it), then
commit and push, or open a pull request; the next deploy applies it. To
delete such an app, remove its file in a pull request. See
[deploying from git](../plugin/skills/deploy-from-git/SKILL.md) in the plugin
for how the repo path works.

### JSON for scripts and agents

Each command prints JSON when its output is not a terminal, or when you add
`--json`:

```sh
remix apps --json
```

Errors go to standard error. The exit code says how it went:

| Code | Meaning |
|---|---|
| 0 | Done |
| 1 | RemixCloud refused or the call failed; the message says why |
| 2 | The command was called wrong, such as a missing `--confirm` or an unreadable settings file |
| 3 | `remix apply` needs `--plan`, since it cannot ask |

Account features that are not open to the CLI yet answer
`"available": false` with the link to the panel page that does the same.

## The live screen

`remix` with no arguments opens a full-screen view of your tenant: your
projects, the apps of one and their state, the selected app's details, the
deploys from your repo, your domains and the month so far. It reads
everything again every 10 seconds.

| Key | What it does |
|---|---|
| ↑ ↓ or j k | Selects an app |
| Enter | Shows the app's conditions and settings |
| s, x, R | Starts, stops or restarts the selected server, after you say yes |
| p | Plans a change to the selected app: type one `path=value`, see the price, then say yes or no. A change that raises your bill shows a link: approve it in the panel before you say yes |
| Tab | Shows the next project |
| r | Reads everything again now |
| q or Esc | Quits |

The screen is for people. Agents use the commands.

## `remix mcp`: the tools for a local agent

`remix mcp` serves the same tools as the remote MCP server, over stdio, with
your CLI sign-in. Use it for agents that run local MCP servers. Add it with
this configuration, in the file your agent reads for MCP servers:

```json
{
  "mcpServers": {
    "remixcloud": {
      "command": "remix",
      "args": ["mcp"]
    }
  }
}
```

In Claude Code:

```sh
claude mcp add remixcloud -- remix mcp
```

Through `remix mcp`, the tool `write_app_file` writes the file in your
checkout itself: start your agent in the repo's folder.

## CI and other headless use

Two environment variables sign `remix` in without a person:

| Variable | What it holds | Reaches |
|---|---|---|
| `REMIXCLOUD_LOGIN` | An offline sign-in made with `remix login --device --save-to <file>` | Your apps and your account |
| `REMIXCLOUD_TOKEN` | A token made in the RemixCloud panel at app.remixcloud.com, starting with `rcp_` or `rco_` | Your account only: domains, people, usage and invoices, not apps |

To make the sign-in for CI:

```sh
remix login --device --save-to login.json
```

`--save-to` writes the sign-in to the file, readable only by you, and does
not keep it on this machine. Copy the file's contents into your CI's secret
`REMIXCLOUD_LOGIN`, then delete the file. `remix` never prints it.

Keep either one as a secret in your CI, never in a repo. A token can be
deleted in the panel at any time, and a sign-in can be signed out (see
[security](security.md)).

`REMIXCLOUD_CONFIG_DIR` moves the folder where `remix` keeps its files, and
then keeps the sign-in there too, instead of in the keychain.
