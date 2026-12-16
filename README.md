# RemixCloud agent kit

Let your AI agent run your [RemixCloud](https://remixcloud.com) apps. You
ask in plain words; your agent adds servers, databases and buckets, attaches
your domains, deploys from your repo and explains your bill. It shows you
the price before it spends anything, asks you to type a name before it
deletes anything, and never sees your passwords.

An agent connected to RemixCloud signs in as you, after you approve it, and
can do only what you can do in the dashboard.

## What is here

| Part | For | Quick start |
|---|---|---|
| Remote MCP server | Claude, ChatGPT, Cursor and any agent that takes a URL | Add `https://mcp.remixcloud.com/mcp` and sign in |
| Claude Code plugin | Claude Code: skills, commands and the MCP server | `/plugin marketplace add remixcloud/agent-kit` |
| `remix` CLI | Your terminal, and agents with a shell | Download from [releases](https://github.com/remixcloud/agent-kit/releases), then `remix login` |
| Prompt pack | Codex, Gemini, Windsurf and every other agent | Paste [`prompts/AGENTS.md`](prompts/AGENTS.md) into your repo |

## Quick start

### Claude Code

```text
/plugin marketplace add remixcloud/agent-kit
/plugin install remixcloud@remixcloud
/mcp
```

Pick `remixcloud` in `/mcp` and sign in. Then ask, for example: "Add a small
Postgres database for my app" or `/remixcloud:status`.
[More](docs/plugin.md).

### Claude, ChatGPT, Cursor and other agents that take a URL

Add a custom connector, or an MCP server, with this address, and sign in:

```text
https://mcp.remixcloud.com/mcp
```

[Step by step for each app](docs/mcp.md).

### The CLI

Download `remix` for macOS, Linux or Windows from the
[releases](https://github.com/remixcloud/agent-kit/releases), put it on your
PATH, then:

```sh
remix login
remix          # the live view of your apps
remix apps     # or one command at a time
```

`remix mcp` serves the tools to agents that run local MCP servers.
[More](docs/cli.md).

### Any other agent

Connect it with the MCP server or the CLI, then paste
[`prompts/AGENTS.md`](prompts/AGENTS.md) into your repo's agent instructions,
or [`prompts/system-prompt.md`](prompts/system-prompt.md) into a chat app's
instructions. The [task prompts](prompts/tasks/) cover common jobs.
[More](docs/prompts.md).

## Docs

- [The remote MCP server](docs/mcp.md)
- [The Claude Code plugin](docs/plugin.md)
- [The `remix` CLI](docs/cli.md)
- [The prompt pack](docs/prompts.md)
- [Security](docs/security.md): what an agent can and cannot do, and how to
  take its access back

## Help

Write to hello@remixcloud.com, any day. The first reply comes within one
business day.

## Privacy

The MCP server and the CLI act only as you, and keep nothing about you
between calls. See RemixCloud's [privacy policy](https://remixcloud.com/legal/privacy).

## The source

Everything here is open source, so you, or your agent, can read what the
tools do before you trust them:

- `crates/core`: sign-in, the tools, prices and plans, shared by the CLI and
  the MCP server
- `crates/cli`: the `remix` CLI and its live screen
- `crates/mcp`: the remote MCP server
- `plugin/`, `prompts/`, `docs/`: the Claude Code plugin, the prompt pack and
  these docs

Build the CLI yourself with Rust installed: `cargo build --release -p remix`.
The binary lands in `target/release/remix`.

## License

[Apache-2.0](LICENSE). Copyright 2026 Vista Tech & Art GmbH.
