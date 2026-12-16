# The prompt pack

The prompt pack gives agents other than Claude Code the same knowledge the
plugin gives Claude Code: how to manage RemixCloud from your repo or from a
chat, prices first, typed deletes and no passwords in the chat. It lives in
the [`prompts/`](../prompts/) folder.

| File | Use it for |
|---|---|
| [`prompts/AGENTS.md`](../prompts/AGENTS.md) | A block you paste into your repo's agent instructions (`AGENTS.md`, `CLAUDE.md`, `GEMINI.md` or your agent's own file) |
| [`prompts/system-prompt.md`](../prompts/system-prompt.md) | Instructions for a chat agent connected to the RemixCloud MCP server |
| [`prompts/tasks/`](../prompts/tasks/) | Prompts for one job each, which anyone can copy into their agent |

## Use it in three steps

1. **Connect your agent** to RemixCloud: by URL with the
   [MCP server](mcp.md), or with the [`remix` CLI](cli.md).
2. **Give it the instructions:** paste `AGENTS.md` into your repo, or
   `system-prompt.md` into your chat app's instructions.
3. **Ask** in your own words, or copy a task prompt and fill in the parts in
   [brackets].

## By agent

| Agent | Connect | Instructions |
|---|---|---|
| ChatGPT | A custom connector with the MCP address | `system-prompt.md` in a project's instructions or your custom instructions |
| Claude (web and desktop) | A custom connector with the MCP address | `system-prompt.md` in a project's instructions |
| Cursor | The MCP address in its MCP settings | `AGENTS.md` in your repo |
| Codex | The MCP address in its MCP settings, or `remix mcp` | `AGENTS.md` in your repo |
| Gemini CLI | The MCP address in its settings, or `remix mcp` | The block in `GEMINI.md`, or set it to read `AGENTS.md` |
| Windsurf | The MCP address in its MCP settings, or `remix mcp` | `AGENTS.md` in your repo |
| Any agent with a shell | `remix login`, then `remix <command> --json` | `AGENTS.md`, or your agent's instructions file |

Agents and their menus change often. If a step above does not match what you
see, look for "MCP", "connectors" or "custom instructions" in your agent's
settings.

The pack's [README](../prompts/README.md) has the details.
