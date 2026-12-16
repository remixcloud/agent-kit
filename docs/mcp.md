# Connect an agent with the remote MCP server

The RemixCloud MCP server lets any agent that speaks MCP run your RemixCloud
apps for you. It lives at one address:

```text
https://mcp.remixcloud.com/mcp
```

It acts as you, with your own rights. An agent connected to it can do what
you can do in the dashboard, and nothing more.

## Claude Code

```sh
claude mcp add --transport http remixcloud https://mcp.remixcloud.com/mcp
```

Then, inside Claude Code, run `/mcp`, pick `remixcloud` and sign in.

The [RemixCloud plugin](plugin.md) adds the same server together with skills
and commands, so with the plugin you skip the command above and only run
`/mcp` to sign in.

## Claude (claude.ai and Claude Desktop)

1. Open Settings, then Connectors.
2. Add a custom connector. Name it RemixCloud, and give it the address
   `https://mcp.remixcloud.com/mcp`.
3. Connect it and sign in.

On a Team or Enterprise plan, an admin may need to add the connector first.

## ChatGPT

In ChatGPT's settings, find connectors (or apps), and add a custom connector
with the address `https://mcp.remixcloud.com/mcp`. Your plan may need
developer mode turned on for custom connectors. Then sign in when ChatGPT
asks.

## Cursor

Add the server in Cursor's MCP settings, or in `.cursor/mcp.json` in your
project (or `~/.cursor/mcp.json` for every project):

```json
{
  "mcpServers": {
    "remixcloud": {
      "url": "https://mcp.remixcloud.com/mcp"
    }
  }
}
```

Cursor then asks you to sign in.

## Other agents

Any agent that supports remote MCP servers over HTTP with sign-in (OAuth) can
use the address above. If yours supports only local servers, use the
[`remix` CLI](cli.md) and its `remix mcp` command instead.

For better results, also give the agent the [prompt pack](prompts.md)
instructions.

## What sign-in asks

1. Your browser opens RemixCloud's sign-in page. Check that the address is on
   `remixcloud.com`. Sign in as you do for the dashboard, with your two-step
   sign-in.
2. A consent screen names the agent that asks for access, and what it asks
   for:
   - who you are;
   - your groups, which say which organizations and tenants you belong to and
     your role in each;
   - to stay signed in, so you do not sign in for every chat;
   - to use RemixCloud as you, through this server.
3. Approve it, and the agent is connected. If you do not recognize the agent,
   decline.

You can take the access back at any time. See [security](security.md).

## The tools

| Tool | What it does | Kind |
|---|---|---|
| `whoami` | You, your organizations, the tenant and your role | Read only |
| `list_projects` | Your organization's projects; the first is your tenant itself | Read only |
| `create_project` | Makes a new project, for example for staging | Changes things |
| `list_kinds` | The kinds of app your tenant can create | Read only |
| `describe_kind` | A kind's settings, defaults, sizes and how it is priced | Read only |
| `list_apps` | Every app, its state, how it is managed and its monthly estimate | Read only |
| `get_app` | One app: settings, state, addresses, and the names of its Secrets, never their values | Read only |
| `plan_app` | A dry run of a create or change, with the monthly price and a plan ID. Nothing is written | Read only |
| `apply_app` | Applies a planned change | Changes things |
| `delete_app` | Deletes an app and its data. You type its exact name to confirm | Destructive |
| `write_app_file` | Gives the file for an app, with its path, for your repo. Through `remix mcp` it also writes the file in your checkout | Read only on RemixCloud |
| `power_server` | Starts, stops or restarts a server | Changes things |
| `deploy_status` | Your connected repo, branch and folder, the last deployed commit and your encryption key | Read only |
| `connect_repo` | The link where you connect GitHub in your browser | Read only |
| `list_domains` | Your domains, where they point, the records to set and whether they are proven | Read only |
| `add_domain` | Adds a domain and gives the records to set | Changes things |
| `remove_domain` | Removes a domain. You type the domain to confirm | Destructive |
| `list_people` | The people in your organization and their roles | Read only |
| `usage` | The month so far, per app, against your limits | Read only |
| `list_invoices` | Your invoices and the next charge | Read only |

Chat apps usually ask you before a tool that changes things runs, and always
before a destructive one. A tool that is not ready yet answers
`not_available` with a link to the page that does the same.

## If something goes wrong

- **The agent says it needs to sign in again.** Sign-in lasts for weeks, not
  forever. Sign in again the same way (in Claude Code, `/mcp`).
- **A tool says you may not do something.** Your role does not allow it. An
  admin of your organization can change roles.
- **Anything else:** write to hello@remixcloud.com.
