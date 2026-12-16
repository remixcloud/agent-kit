# Security: what an agent can and cannot do

You stay in charge. These are the rules every part of the agent kit follows.

## An agent can do only what you can do

When you connect an agent, it signs in as you. It gets exactly your rights in
the dashboard: the organizations you belong to, and your role in each. If you
can only view a tenant, so can your agent. The RemixCloud MCP server holds no
key of its own; it acts only with your sign-in. Between calls it keeps
nothing about you but short-lived sign-in tokens in memory.

## You approve every agent

Signing in an agent shows a consent screen that names the agent and what it
asks for. Nothing is granted until you approve it there. Sign-in always uses
your two-step sign-in. Check that the page is on `remixcloud.com` before you
type anything.

## Prices before spending

Every create or resize is planned first. The plan shows what changes and the
monthly price, and the agent must show you that price and wait for your yes.
The plan is valid for 15 minutes and only for exactly what was planned, so
nothing different can be applied with it. Your tenant's quota and your
account's limits still hold, whatever an agent does.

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

1. **Sign it out.** In your RemixCloud account settings, where you manage
   your password and two-step sign-in, find the signed-in sessions and the
   applications you allowed. Sign out the agent's session, or remove its
   access. The agent then has to ask you to sign in again.
2. **Remove the connector** from the agent: in Claude Code, run `/mcp`, pick
   `remixcloud` and clear its authentication, or `claude mcp remove remixcloud`, or uninstall the
   plugin; in a chat app, remove the RemixCloud connector in its settings.
3. **For CI:** delete a `rcp_` or `rco_` token in the panel, and sign out a
   `REMIXCLOUD_LOGIN` sign-in as in step 1.

Do both steps 1 and 2 when you stop using an agent, or if you think it did
something you did not ask for. Then write to hello@remixcloud.com if you
want us to look at what happened.

## Report a problem

Write to hello@remixcloud.com if you see anything wrong. Never put a
password or token in the email.
