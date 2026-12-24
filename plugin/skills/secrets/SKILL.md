---
name: secrets
description: Keep secret values out of plain text in a RemixCloud deploy repo. Covers the tenant's encryption key, a .sops.yaml rule for the deploy folder, having the person encrypt with sops on their own machine, and checking a file before it is committed. Use before committing any app file that holds a password, token, private key or a cloud-init with credentials, and whenever the person asks how to store a secret for RemixCloud.
---

# Secrets in the repo

Most apps need no secret in the repo at all. RemixCloud makes the passwords
for databases, Redis, buckets and the like, and keeps them in Secrets that
other apps in the tenant read by name. `get_app` names those Secrets, and the
person sees the values in the dashboard. Never copy those values into the
repo.

A value the person brings, such as a token inside a server's `cloudInit` or a
password they choose for a NATS user, must be encrypted before it is
committed. RemixCloud's deploy decrypts it when it applies the file.

## You never see the value

Never print, read, ask for, paste or log a secret value, and never put one in
a commit message, a pull request or the chat. You write the file with a
placeholder, and the person puts the real value in on their own machine.

## The encryption key

`deploy_status` gives the project's **encryption key**, a public key that
starts with `age1`. Each project has its own, so pass `project` for any but
the first: a value encrypted with another project's key does not deploy. It
only locks: anyone can encrypt with it, and only RemixCloud's deploy can
decrypt. So once a value is encrypted, neither the
person nor you can read it back from the repo. Tell the person to keep the
plain value in their password manager.

## 1. Add the rule once

Create `.sops.yaml` at the root of the repo, with the encryption key from
`deploy_status` and the deploy folder it names:

```yaml
creation_rules:
  - path_regex: deploy/.*\.ya?ml$
    encrypted_regex: ^(cloudInit|password|token)$
    age: age1...   # the encryption key from deploy_status
```

When two projects deploy from this repo, write one rule for each folder, with
that project's key.

`encrypted_regex` lists the setting names whose values get encrypted. All
other settings stay readable, so a pull request still shows what changes. Add
a name to the list when an app keeps a secret under another name. Commit
`.sops.yaml`; it holds only the public key.

## 2. Write the file with a placeholder

Write the app file as usual (`write_app_file`), with `REPLACE_ME` where the
secret goes, for example:

```yaml
spec:
  cloudInit: |
    #cloud-config
    runcmd:
      - [ sh, -c, "echo REPLACE_ME > /etc/myapp/token" ]
```

Do not commit yet. Tell the person which file and which placeholder.

## 3. The person fills it in and encrypts

Ask the person to do this on their own machine, from the root of the repo:

1. Install sops once if they do not have it (on a Mac with Homebrew:
   `brew install sops`; otherwise from the sops releases on GitHub).
2. Open the file in their editor, replace `REPLACE_ME` with the real value,
   and save.
3. Run `sops -e -i deploy/vminstance-web.yaml` (with their file's path).

## 4. Check before the commit

Check that the file is encrypted without showing any value:

```sh
grep -c 'ENC\[' deploy/vminstance-web.yaml     # 1 or more: values are encrypted
grep -c 'REPLACE_ME' deploy/vminstance-web.yaml # must be 0
grep -c '^sops:' deploy/vminstance-web.yaml     # must be 1
```

Only then commit and open the pull request. If any check fails, do not commit,
and ask the person to run step 3 again.

## Changing an encrypted value

The encrypted file cannot be opened again on the person's machine. To change
a value, write the file again with placeholders, have the person fill in
every secret value from their password manager, and encrypt it again (steps
2 to 4).

## If a plain secret was committed

Removing it in a new commit is not enough: it stays in the history, and a
pushed repo may already be copied. Tell the person plainly that the secret is
exposed and must be replaced at its source (a new token, a new password).
Then encrypt the new value as above.
