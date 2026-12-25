# Changes

What each release of the `remix` CLI, the agents' tools and the Claude Code
plugin brings. To update the CLI, download the file for your system from the
[releases](https://github.com/remixcloud/agent-kit/releases) and put the new
`remix` where the old one is. To update the plugin, run
`/plugin marketplace update remixcloud` in Claude Code.

## 0.4.0

This release has the new prices. You get processor and disk with the memory
you choose.

- **Update before you add or change an app.** With 0.3.0 and earlier you see
  the old prices, and we refuse a new or bigger app, because the price you saw
  is wrong.
- You get half a vCPU and 5 GB of disk free with each GB of memory, up to
  8 vCPU and 80 GB, for each server and each copy of a database. Every price
  that `remix` and your agent show you counts that. The prices are at
  https://remixcloud.com/pricing.
- When you plan a change to a server or its disk, the price covers both,
  because the disk's free GB come with the server's memory.
- An app may have one vCPU for each GB of memory, and always one. If you ask
  for more, `remix plan` tells you the most you can have.
- When you empty the folder you deploy from, your agent tells you that the apps
  in it are deleted, with their data.

## 0.3.0

Projects. An organization keeps its apps apart in projects, such as staging
and production, and an owner can give a member only the projects they need.

- **Update before an owner limits you to chosen projects.** With 0.2.0 you see
  a project's name where your organization's should be, and you get nothing
  back from a command that names your organization. With 0.3.0 you work in the
  projects you reach, and you name one with `--project` when you reach several.
  `remix login` and `remix whoami` name the project beside the organization,
  and you start in your first project on the live screen.
- `remix projects`: each project's address and limits.
- `remix projects create <name>`: `--cpu`, `--memory`, `--disk` and `--cluster`
  set the new project's limits. Without them, you start with a quarter of your
  organization's.
- `remix deploys` and `remix connect`: `--project <name>` picks the project, so
  you can connect a different repo, branch or folder to each one.
- For agents: `list_projects` gives each project's address and limits, and what
  is left for another one, and `deploy_status` and `connect_repo` take a
  project. When a deploy from git fails, your agent sees which file or app is
  wrong and what is wrong with it, and the plugin's skills tell it how to fix
  each case.

## 0.2.0

- An owner or an admin approves a change that raises your monthly bill in the
  panel, with a code from their authenticator app. Your agent makes any other
  change after your yes in the chat. An approval is good for an hour, and your
  agent tells you when one was declined or used already.
- You sign in with your RemixCloud account only. A sign-in with any other
  account is refused and ended at once.
- With `remix login --device` you sign in on a machine without a browser, such
  as a server you reach over SSH.
- For a Postgres app, your agent tells you to create a user's password on the
  app's Credentials tab in the dashboard, and to keep it in a Secret your apps
  read. A user that had a password before keeps it until someone creates a new
  one.

## 0.1.0

The first release: the `remix` CLI for macOS, Linux and Windows, the agents'
tools and the Claude Code plugin.
