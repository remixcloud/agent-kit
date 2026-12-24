# Security: what an agent can and cannot do

You stay in charge. These are the rules every part of the agent kit follows.

## An agent can do only what you can do

When you connect an agent, it signs in as you. It gets exactly your rights in
the dashboard: the organizations you belong to, and your role in each. If you
can only view a project, so can your agent, and it can't see a project that
you can't. The RemixCloud MCP server holds no key of its own; it acts only
with your sign-in. Between calls it keeps
nothing about you but short-lived sign-in tokens in memory.

## You approve every agent

Signing in an agent shows a consent screen that names the agent and what it
asks for. Nothing is granted until you approve it there. Sign-in always uses
your two-step sign-in. Check that the page is on `remixcloud.com` before you
type anything.

## Prices before spending

Every create or resize is planned first, and planning changes nothing in your
tenant. The agent shows you what changes and the monthly price.

When a change raises your monthly price, such as a new app or a bigger size,
you approve it in the panel, not in the chat. The agent gives you a link to
a page that shows the change, the app, and the monthly price before and
after. An owner or an admin of your organization approves it there with a
new code from their authenticator app each time, or declines it, which needs
no code. Through the RemixCloud MCP server, the agent can apply the change only
after that approval, only exactly as planned, only once, and only within the
hour.

With the CLI or `remix mcp` on your own computer, you get the same link and
approve the same way. There, though, the checks happen on your computer with
your own sign-in, and an agent that can run commands there holds that sign-in
too, so it could change your apps without them. We can hold an agent to the
approval only when it connects through the RemixCloud MCP server.

A change that doesn't raise your bill, such as a smaller size, applies after
your yes in the chat. Its plan is valid for 15 minutes and only for exactly
what was planned. On the repo path, your merge of the pull request is the
approval.

Your tenant's quota and your account's limits still hold, whatever an agent
does.

## Deletes are typed

Deleting an app deletes its data. Only the nightly backups stay, for 30 days.
To delete an app or remove a domain, the exact name must be typed again, and
chat apps ask you before the tool runs. On the repo path, a delete is a
removed file in a pull request that you merge.

## No secret values

The tools never return a password, token or key. An app's passwords stay in
the dashboard, and in Secrets that your other apps read by name. Values that
must be in your repo are encrypted on your own machine with your encryption
key, which only locks: neither the agent nor anyone reading the repo can
read them back.

## Your repo

When you connect GitHub, RemixCloud asks only to read the contents of the
repos you choose, and reads only the deploy folder. Changes from the repo
reach your tenant only through commits on the branch you connected, so your
own review rules on GitHub apply to agents too.

## Take access back

You can end an agent's access at any time:

1. **Remove it in RemixCloud.** In your panel at app.remixcloud.com, open
   Agents. Under Connected agents you see every agent you allowed, with when
   you allowed it and when it last worked as you. Choose Remove, then Remove
   now. Within 5 minutes the agent stops working as you, and it has to ask
   you to sign in again. The remix CLI shows as RemixCloud CLI. Remove it,
   and you sign the CLI in again on every machine where you use it.
2. **Remove the connector** from the agent: in Claude Code, run `/mcp`, pick
   `remixcloud` and clear its authentication, or `claude mcp remove remixcloud`, or uninstall the
   plugin; in a chat app, remove the RemixCloud connector in its settings.
3. **For CI:** delete a `rcp_` or `rco_` token in the panel, and remove a
   `REMIXCLOUD_LOGIN` sign-in as in step 1. You find it in the list as
   RemixCloud CLI.

Do both steps 1 and 2 when you stop using an agent, or if you think it did
something you did not ask for. Then write to hello@remixcloud.com if you
want us to look at what happened.

## Report a problem

Write to hello@remixcloud.com if you see anything wrong. Never put a
password or token in the email.
