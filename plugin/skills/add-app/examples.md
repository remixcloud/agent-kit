# Worked examples

Every file below is one app, as it sits in the deploy folder on the repo path.
On the direct path, pass the same `kind`, `name` and `spec` to `plan_app` and
`apply_app`, and leave out the label.

The sizes here are small starting points. Use the sizes `describe_kind` lists
for the tenant, and always show the price first, from `plan_app` or
`write_app_file`.

## A Postgres database

`deploy/postgres-main.yaml`:

```yaml
apiVersion: apps.cozystack.io/v1alpha1
kind: Postgres
metadata:
  name: main
  labels:
    remixcloud.com/source: repo
spec:
  replicas: 1          # 2 adds a standby copy, at about twice the price
  size: 20Gi           # storage for the data
  resources:
    cpu: 500m          # half a processor
    memory: 1Gi
  users:
    app: {}            # a user called "app"; its password is made for you
  databases:
    app:
      roles:
        admin:
          - app
```

What to tell the person: the database is reachable from their other apps at
the address `get_app` gives. The password for the user `app` is in the Secret
`get_app` names; they see it in the dashboard. Nightly backups are kept for
30 days.

## A small server with its disk

A server is two apps: a disk with the operating system, and the server that
boots from it. Create the disk first, or both in one pull request.

`deploy/vmdisk-web.yaml`:

```yaml
apiVersion: apps.cozystack.io/v1alpha1
kind: VMDisk
metadata:
  name: web
  labels:
    remixcloud.com/source: repo
spec:
  source:
    image:
      name: ubuntu-24.04   # describe_kind VMDisk lists the images
  storage: 10Gi
```

`deploy/vminstance-web.yaml`:

```yaml
apiVersion: apps.cozystack.io/v1alpha1
kind: VMInstance
metadata:
  name: web
  labels:
    remixcloud.com/source: repo
spec:
  instanceType: u1.small   # 1 processor, 2 GB of memory
  instanceProfile: ubuntu
  disks:
    - name: web            # the VMDisk above
  external: true           # reachable from the internet
  externalMethod: PortList
  externalPorts:           # only these ports are open
    - 22
    - 80
    - 443
  sshKeys:
    - ssh-ed25519 AAAA... the-person@laptop   # their public key, never a private one
```

Notes:

- Ask the person for their SSH public key (the line from their `.pub` file).
  If they have none, help them make one on their own machine with
  `ssh-keygen -t ed25519`. The private key never leaves their machine.
- Once Ready, `get_app` gives the server's public address. They log in with
  `ssh ubuntu@<address>`.
- A disk's `source` is fixed when the disk is made. A new disk starts as a
  copy of the image, so it can take a few minutes before the server first
  boots.
- A larger `instanceType` or more `resources` later restarts the server by
  itself.
- A `cloudInit` that holds a token or password must be encrypted. See the
  `secrets` skill.

## A bucket for files

`deploy/bucket-files.yaml`:

```yaml
apiVersion: apps.cozystack.io/v1alpha1
kind: Bucket
metadata:
  name: files
  labels:
    remixcloud.com/source: repo
spec:
  users:
    app: {}                # can read and write
    reader:
      readonly: true       # can only read
```

What to tell the person: a bucket works with any tool that speaks S3. Each
user's access keys are in a Secret `get_app` names; they see them in the
dashboard. A bucket is billed by what it holds, measured every hour, so its
price grows with the files in it. `describe_kind Bucket` says the rate.

## Redis

`deploy/redis-cache.yaml`:

```yaml
apiVersion: apps.cozystack.io/v1alpha1
kind: Redis
metadata:
  name: cache
  labels:
    remixcloud.com/source: repo
spec:
  replicas: 2
  size: 1Gi
  authEnabled: true        # a password is made for you
```

## NATS messaging

`deploy/nats-events.yaml`:

```yaml
apiVersion: apps.cozystack.io/v1alpha1
kind: NATS
metadata:
  name: events
  labels:
    remixcloud.com/source: repo
spec:
  replicas: 2
  jetstream:
    enabled: true
    size: 5Gi              # storage for streams
  users:
    app: {}                # leave out password and one is made for you
```

If the person sets a `password` for a NATS user, it must be encrypted before
the commit. See the `secrets` skill.

## MariaDB

`deploy/mariadb-shop.yaml`:

```yaml
apiVersion: apps.cozystack.io/v1alpha1
kind: MariaDB
metadata:
  name: shop
  labels:
    remixcloud.com/source: repo
spec:
  replicas: 1
  size: 10Gi
  users:
    shop: {}               # its password is made for you
  databases:
    shop:
      roles:
        admin:
          - shop
```
