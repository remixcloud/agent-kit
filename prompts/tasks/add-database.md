# Add a database

**When to use:** your app needs a database, or your developer asked for one.

**How:** copy the text below into your agent, which must be connected to
RemixCloud. Replace the parts in [brackets].

---

Please add a database for [what it is for, for example "my shop's orders"]
on RemixCloud.

- Use [Postgres, unless my developer asked for MySQL or MariaDB].
- Start with the smallest size that fits. Ask me whether I want a standby
  copy that takes over if the first one fails, and tell me what it adds to
  the price.
- Before you create it, tell me the monthly price. If you create it
  directly, give me the link from `plan_app` and wait until I approve it in
  the panel. Otherwise wait for my yes.
- If my repo is connected to RemixCloud and you are working in it, add the
  database as a file in the deploy folder and open a pull request.
  Otherwise create it directly.
- When it is ready, tell me its address for my app, and the name of the
  Secret that holds its password. Do not show me the password; I will look
  in the dashboard.

---
