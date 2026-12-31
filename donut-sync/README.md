# Donut Sync

The server behind [sync in Donut Browser](https://donutbrowser.com/docs/sync). It
authenticates devices, gives each account its own part of one S3-compatible
bucket, and signs short-lived URLs, so profile files go directly between each
device and storage.

Small files go through the server, many in one compressed request
(`upload-batch`, `download-batch`). The server keeps an index of each active
account's manifests and settings in memory and sends changes to devices as they
happen. Run one instance only: a second one would not see the first one's
changes until it lists storage again, up to 15 minutes later.

To run your own server, use the Docker image `donutbrowser/donut-sync`. The
[self-hosting guide](https://donutbrowser.com/docs/self-hosting) has the
compose file and every environment variable.

## Build and run

```bash
cargo build --release
SYNC_TOKEN=... S3_ENDPOINT=... S3_ACCESS_KEY_ID=... S3_SECRET_ACCESS_KEY=... \
  S3_BUCKET=... ./target/release/donut-sync
```

`.env.example` lists the variables. A `.env` file in the working directory is
also read.

With `SYNC_AT_REST_KEY` set, the server encrypts every object it stores.
Downloads and uploads from current apps go through it, large files in parts.
Older apps still upload straight to storage, and the server encrypts those
files minutes later. Objects stored before
stay readable; `donut-sync migrate-at-rest --help` encrypts them in place, and
`donut-sync verify-at-rest` checks that none is left in plaintext.

A deleted profile stays deleted: the server refuses every upload of it until
the app turns its sync on again, and removes a late one within a day.
`donut-sync remove-leftovers` lists files that earlier versions left under
deleted profiles, and removes them with `--remove`.

## Test

The end-to-end tests run the binary against the S3 server in
`docker-compose.yml`:

```bash
docker compose -f docker-compose.yml up -d --wait
cargo test
docker compose -f docker-compose.yml down -v
```
