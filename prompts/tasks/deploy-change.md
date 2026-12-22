# Put a change live from my repo

**When to use:** you (or your developer) changed something in your repo and
want it live on RemixCloud, or you want your agent to make a change for you.
This needs an agent that works in your repo, such as Claude Code, Codex or
Cursor.

**How:** open your repo in your agent and copy the text below into it.
Replace the part in [brackets].

---

Please make this change on RemixCloud through this repo: [describe the
change, for example "give the server web more memory" or "add a bucket for
photos"].

1. Check with `deploy_status` that this repo is the one connected to
   RemixCloud, and which branch and folder it uses. If it is not connected,
   give me the link to connect it.
2. If the change costs money, tell me the monthly price that
   `write_app_file` gives and wait for my yes.
3. Change only the files in the deploy folder, one app per file. Never
   rename an app, and never put a password or token in a file in plain text.
4. Open a pull request with a short, plain description and the price. If
   the change removes an app, tell me it deletes that app's data and ask me
   to type the app's name first.
5. After I merge, check that the change is live and tell me.

---
