# RemixCloud prompt pack

Ready text that teaches any AI agent to run your RemixCloud apps safely:
prices shown before anything is spent, typed deletes, no passwords in the
chat, and changes through your repo when you have one.

Claude Code users get the same knowledge from the RemixCloud plugin. This
pack is for every other agent: ChatGPT, Cursor, Codex, Gemini, Windsurf or
any agent you use.

## What is in it

| File | What it is | Where it goes |
|---|---|---|
| [AGENTS.md](AGENTS.md) | How to manage RemixCloud from your repo | Paste it into your repo's agent instructions file |
| [system-prompt.md](system-prompt.md) | How to manage RemixCloud from a chat app | Paste it into the chat app's instructions |
| [tasks/](tasks/) | Prompts for one job each, written for anyone | Copy one into your agent when you need it |

The task prompts:

- [first-app.md](tasks/first-app.md): put your first app online.
- [add-database.md](tasks/add-database.md): add a database.
- [attach-domain.md](tasks/attach-domain.md): use your own domain.
- [deploy-change.md](tasks/deploy-change.md): put a change live from your repo.
- [check-bill.md](tasks/check-bill.md): understand your bill.
- [fix-broken-app.md](tasks/fix-broken-app.md): find out why something is
  not working.

## Step 1: connect your agent to RemixCloud

The prompts need the RemixCloud tools. Connect them one of two ways:

- **By URL**, for agents that take a remote MCP server: add
  `https://mcp.remixcloud.com/mcp`, then sign in when the agent asks. See
  [the MCP guide](../docs/mcp.md).
- **Through the `remix` CLI**, for agents that run commands or local MCP
  servers: install it, run `remix login`, then either let the agent run
  `remix <command> --json` or add `remix mcp` as a local server. See
  [the CLI guide](../docs/cli.md).

## Step 2: give your agent the instructions

**In a repo** (Codex, Cursor, Windsurf, Gemini CLI, Claude Code and most
coding agents): paste the whole of [AGENTS.md](AGENTS.md), markers included,
into the instructions file your agent reads at the root of your repo:

| Agent | File |
|---|---|
| Codex, Cursor, Windsurf and most others | `AGENTS.md` |
| Claude Code | `CLAUDE.md` (or install the plugin instead) |
| Gemini CLI | `GEMINI.md`, or set it to read `AGENTS.md` |

If your agent uses another file, paste it there. The markers
`<!-- remixcloud:start -->` and `<!-- remixcloud:end -->` let you replace the
block with a newer one later.

**In a chat app** (ChatGPT, Claude, Gemini and others): paste the text of
[system-prompt.md](system-prompt.md) into the place for lasting instructions,
such as a project's instructions or custom instructions.

## Step 3: ask

Talk to your agent in your own words, or copy a task prompt and fill in the
parts in [brackets]. Your agent shows you the price before it creates or
grows anything. You approve a change that raises your bill in the panel,
through a link your agent gives you, with a code from your authenticator
app. For anything else, your agent waits for
your yes.

## Keeping it current

The pack changes with RemixCloud's tools. Check the
[releases](https://github.com/remixcloud/agent-kit/releases) now and then
and replace the block between the markers.
