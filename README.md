# Gigaset Central Phonebook

[![Tests and Docker](https://github.com/jordiboehme/gigaset-central-phonebook/actions/workflows/docker-publish.yml/badge.svg)](https://github.com/jordiboehme/gigaset-central-phonebook/actions/workflows/docker-publish.yml)

A web-based phonebook management server that generates XML phonebook files for Gigaset DECT phone systems. Features a responsive web UI for managing contacts and serves the phonebook XML directly to Gigaset devices.

[![ko-fi](https://ko-fi.com/img/githubbutton_sm.svg)](https://ko-fi.com/V7V31T6CL9)

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/images/screenshot-light.png">
  <img alt="List of contacts in the web interface" src="docs/images/screenshot.png">
</picture>

## Compatible Devices

- Gigaset N870/N870E IP PRO (up to 2000 entries)
- Gigaset N770 IP PRO (up to 2000 entries)
- Gigaset N670 IP PRO (up to 2000 entries)
- Gigaset N610 IP PRO (up to 2000 entries)
- Gigaset N530 IP PRO (up to 500 entries)

## Features

- **Web UI** - Responsive, mobile-friendly interface for managing contacts, with a dark and a light theme
- **Gigaset Refresh** - Tells your Gigaset device to load the phonebook again after a change
- **Phone Number Formatting** - Automatic conversion of international numbers (+49...) to local dial format (0...)
- **vCard Import** - Import contacts from `.vcf` files (supports vCard 3.0/4.0)
- **JSON Import/Export** - Backup and restore phonebook with merge or replace options
- **Duplicate Detection** - Automatic detection of duplicate contacts during import with options to ignore, replace, or merge
- **Phonebook Validation** - Detect entries without phone numbers and duplicate numbers
- **XML Endpoint** - Serves Gigaset-compatible XML at `/phonebook.xml`
- **Authentication** - Optional HTTP Basic auth for the web UI
- **Docker Support** - Ready-to-use Docker and Docker Compose configuration, the image is smaller than 4 MB

## Setup

### Prerequisites

- Docker **or** Rust (only to build it yourself)

### Option 1: Docker Compose (Recommended)

```bash
docker compose up -d
```

To stop:

```bash
docker compose down
```

Change `AUTH_USER` and `AUTH_PASS` in `docker-compose.yml` first.

To update to the latest release:

```bash
docker compose pull
docker compose up -d
```

The image runs on amd64, arm64 and armv7. It has no shell, `docker exec` only works with `phonebook healthcheck` and `phonebook --version`.

### Option 2: Build it yourself

Install [Rust](https://rustup.rs) and a C compiler. Then run:

```bash
cargo run --release
```

The server starts at http://localhost:3000

## Configuration

| Variable    | Description                    | Default  |
| ----------- | ------------------------------ | -------- |
| `PORT`      | Server port                    | `3000`   |
| `AUTH_USER` | Basic auth username (optional) | -        |
| `AUTH_PASS` | Basic auth password (optional) | -        |
| `DATA_DIR`  | Directory for phonebook data   | `./data` |

Set these in your environment or in `docker-compose.yml`. The login protects everything except `/phonebook.xml`, because the phones can't log in.

### Backup

All data is in the data directory (`./data` with the Docker Compose file). Copy the whole directory, it also contains the key for the stored Gigaset password. To save only the contacts, use the export in the web interface.

## Usage

### Web Interface

Open http://localhost:3000 to manage contacts:

- Add, edit, and delete contacts
- Import contacts from vCard or JSON files with duplicate detection
  - **Ignore**: Skip duplicate contacts, keep existing entries
  - **Replace**: Overwrite existing entries with imported data
  - **Merge**: Fill empty phone fields from imported data
- Export phonebook as JSON backup
- Validate phonebook for issues

### Phone Number Formatting

Some Gigaset devices may not support dialing numbers with the + prefix. The Settings page allows you to enable automatic phone number conversion:

- **Local numbers**: `+4917612345678` → `017612345678` (country code replaced with 0)
- **International numbers**: `+34609123456` → `0034609123456` (+ replaced with 00)
- **Optional zero**: `+49 (0)176 12345678` → `017612345678` (the `(0)` is dropped)

Configure your local country code in Settings to ensure local numbers are converted correctly. Existing contacts can be bulk-converted with the button "Apply Transformations to All Entries".

### HTTPS

The server itself only speaks HTTP. If you want HTTPS for the web interface, put a reverse proxy like Traefik in front of it.

### Gigaset Device Configuration

Configure your Gigaset device to fetch the central phonebook from:

```
http://<your-server-ip>:3000/phonebook.xml
```

Refer to your device's administration guide for the exact setting location (typically under **Settings > Telephony > Central Phonebook**).

### Refresh the Phonebook on the Device

Gigaset devices load the phonebook from time to time. If you don't want to wait after a change, let the server tell your device:

1. Open the Settings page and enter the address, username and password of your Gigaset device.
2. Click "Test Connection" and then "Save Settings".
3. Click "Refresh Phonebook Now". After later changes, a reminder with a refresh button appears above your contacts.

The password is stored encrypted. The refresh doesn't work while another admin is logged in on the device.

## Phonebook Constraints

- Maximum 2000 entries (500 for N530)
- Maximum 2MB file size
- Name fields limited to 32 characters each
- Up to 6 phone numbers per contact (2 office, 2 mobile, 2 home)

## License

MIT
