# The Claude Code plugin

The RemixCloud plugin teaches Claude Code to run your RemixCloud apps: how
to add an app at the right size, how to deploy from your repo, how to keep
secrets out of it, how to attach a domain and what to do when something
breaks. It also connects the RemixCloud MCP server.

## Install

In Claude Code:

```text
/plugin marketplace add remixcloud/agent-kit
/plugin install remixcloud@remixcloud
```

Then sign in:

```text
/mcp
```

Pick `remixcloud` and sign in in the browser that opens. See
[what sign-in asks](mcp.md#what-sign-in-asks).

## What it includes

**The MCP server** `https://mcp.remixcloud.com/mcp`, with every RemixCloud
tool (see [the tool list](mcp.md#the-tools)). In Claude Code its tools are
named `mcp__plugin_remixcloud_remixcloud__<tool>`.

**Skills**, which Claude loads by itself when they fit what you ask. You can
also call one by name:

| Skill | What it teaches |
|---|---|
| `/remixcloud:remixcloud` | What RemixCloud is, the tools, the two ways to change an app, the safety rules, and how to talk about it in plain words |
| `/remixcloud:add-app` | Choosing a kind and a size, showing the price first, worked examples for a database, a server with its disk and a bucket |
| `/remixcloud:deploy-from-git` | Connecting your repo, the deploy folder, pull requests, checking a deploy, restarts and updates |
| `/remixcloud:secrets` | Encrypting secret values with your encryption key before they reach the repo |
| `/remixcloud:domains` | Connecting your domain, with our nameservers or your DNS, and your mail |
| `/remixcloud:troubleshoot` | Finding out why something does not work, and when to write to support |

**Commands** for common jobs:

| Command | What it does |
|---|---|
| `/remixcloud:status [app]` | A short summary of your apps, deploys, domains and the month so far |
| `/remixcloud:add <what you need>` | Adds an app from a plain description, with the price first |
| `/remixcloud:deploy [change]` | Checks that this repo deploys to RemixCloud and takes a change to a pull request |
| `/remixcloud:domain <domain>` | Connects a domain and walks you through it, one step at a time |
| `/remixcloud:bill [question]` | Explains your usage and invoices in plain words |

## With the CLI

The plugin ships no program. If you also install the [`remix` CLI](cli.md),
the skills can use it when the MCP server is not connected, and you get the
live screen in your terminal.

## Update and remove

```text
/plugin marketplace update remixcloud
/plugin uninstall remixcloud@remixcloud
```

Removing the plugin removes its connection too. To take back the access you
granted at sign-in, see [security](security.md).
