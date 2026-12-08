<div align="center">

![RustDeck Banner](assets/banner.svg)

<br />

[![CI](https://github.com/DarrenLuo/rustdeck/actions/workflows/ci.yml/badge.svg)](https://github.com/DarrenLuo/rustdeck/actions/workflows/ci.yml)
[![Docker](https://github.com/DarrenLuo/rustdeck/actions/workflows/docker.yml/badge.svg)](https://github.com/DarrenLuo/rustdeck/actions/workflows/docker.yml)
[![GitHub Release](https://img.shields.io/github/v/release/DarrenLuo/rustdeck?style=flat-square&color=0EA5E9)](https://github.com/DarrenLuo/rustdeck/releases)
[![GitHub Stars](https://img.shields.io/github/stars/DarrenLuo/rustdeck?style=flat-square&color=F59E0B)](https://github.com/DarrenLuo/rustdeck/stargazers)
[![License: Apache-2.0](https://img.shields.io/badge/License-Apache--2.0-10B981?style=flat-square)](./LICENSE)
[![Rust](https://img.shields.io/badge/Rust-1.94%2B%20%7C%20Axum%20%2B%20SeaORM%202-F97316?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![React](https://img.shields.io/badge/Frontend-React%2019%20%2B%20TypeScript-06B6D4?style=flat-square&logo=react&logoColor=white)](https://react.dev/)
[![Database](https://img.shields.io/badge/Database-SQLite%20%7C%20PostgreSQL%20%7C%20MySQL-38BDF8?style=flat-square)](#multi-db)

[简体中文](./README.md) · **English**

**Open-source, lightweight, single-binary RustDesk self-hosted control plane & API server**

Native compatibility with RustDesk desktop & mobile login protocols · Embedded zero-dependency modern Web Console · Out-of-the-box SQLite / PostgreSQL / MySQL support

[Features](#features) · [Web Console](#web-console) · [Architecture](#architecture) · [Quick Start](#quick-start) · [Client Setup](#client-setup) · [Webhooks & WOL](#webhooks-wol) · [Multi-Database](#multi-db) · [CLI Ops](#cli-ops) · [Env Vars](#env-vars)

</div>

---

> [!IMPORTANT]
> **Independent Project & Trademark Disclaimer**
>
> **RustDeck** is an independent third-party open-source project released under the **[Apache License 2.0](./LICENSE)**. It is not affiliated with, associated with, sponsored by, or endorsed by the official RustDesk team or **Purslane Tech Pte. Ltd.**
>
> **RustDesk** is a registered trademark of **Purslane Tech Pte. Ltd.** This project interoperates strictly via publicly observable client HTTP protocol interfaces. All backend services, frontend UI, database models, and visual assets are written independently from scratch — **zero source code or proprietary commercial components were copied or derived from the official AGPL-3.0 repository**.

---

## Why RustDeck?

The official open-source `hbbs` / `hbbr` servers handle **ID registration, NAT hole punching, and relay forwarding**, but do not include user accounts, cross-device address book sync, policy enforcement, or session auditing. Switching across multiple desktops, laptops, and phones often means tracking device IDs and passwords manually without centralized security governance.

**RustDeck** is built with **modular Rust (Axum) + SeaORM multi-database storage** and a **React 19 + TypeScript + Tailwind CSS Web Console**. Frontend assets are embedded directly into the single `rustdeck` binary at compile time via `rust-embed`—with zero external runtime or CDN dependencies. Run it standalone alongside your existing `hbbs`/`hbbr`, pair it with public relay servers, or deploy the entire self-hosted stack with the included Docker Compose file.

---

<a id="features"></a>
## ✨ Core Features

| Module | Highlights |
| --- | --- |
| **🖥️ Built-In Browser Web Remote Control** | **100% clean-room Apache-2.0 implementation** reusing port `21114`, interoperating directly with unmodified official RustDesk desktop clients (Windows / macOS / Linux) with zero extra software on remote PCs; lightweight pure-Rust backend bridge (**zero video/audio transcoding**, ~1–2 MB RAM / <1% CPU per session, LAN direct first with automatic `hbbr` relay fallback); lazy-loaded frontend chunk with **dual-track hardware decoding** (ultra-low-latency **WebCodecs GPU** over HTTPS / localhost, automatic **Live WebM MSE GPU** over plain HTTP LAN); includes **on-demand streaming File Transfer** (zero server disk staging & file audits), **on-demand Opus audio passthrough**, **remote Privacy Mode toggle**, **exponential-backoff auto-reconnect**, **prehash-only Remember Password**, **Mobile/Tablet Touchpad Mode & quick-key strip**, **server-enforced Read-Only mode & tamper-resistant dynamic session watermark**, **one-time / time-limited Guest Share Links (`/share/:token`, with optional passcode, max-use limits, expiry auto-disconnect & instant live revoke kick)**, multi-monitor switching, quality presets, physical scancode & local IME input, bidirectional text clipboard, click-to-accept / 2FA, and live admin kick. |
| **🔑 OIDC / OAuth2 Enterprise SSO** | Zero-restart Admin UI supporting standard **OIDC Discovery** (Authentik, Keycloak, Authelia, Pocket ID, Casdoor, Azure AD, Google) and manual OAuth2 endpoints (e.g. GitHub); **PKCE (`S256`)** enforcement, **JIT user provisioning**, dynamic **`admin_group` role synchronization**, and stable `(provider, sub)` identity binding (username collisions never hijack unlinked local accounts); works seamlessly for **both the Web Console AND official native RustDesk desktop/mobile clients**. |
| **👥 Fine-Grained Group Roles & Team Governance** | Assign per-member device group roles: **`view_only` (server-enforced read-only viewing)**, **`control` (full remote control)**, and **`manage` (group ops: WOL wake, session kick & guest share link creation)**; enforce dynamic anti-leak session watermarks per device group or globally via env var. |
| **🔐 Native Client Login & Cross-Device Sync** | Full compatibility with official Windows / macOS / Linux / Android / iOS RustDesk client login and telemetry protocols (including native quirks such as omitted `Content-Type: application/json` headers); continuously records hostname, OS, CPU, memory, and online heartbeats so signing in on a new device syncs your fleet automatically; includes an optional pure-Rust **`hbbs` TCP `KeyExchange` transparent handshake proxy** (supporting v0/v1 encrypted handshakes and anonymous plaintext passthrough) to permanently resolve `Failed to secure tcp: deadline has elapsed` on signed-in 1.4.x/1.5.x+ clients against open-source `hbbs`. |
| **📒 Address Book v2/v1 & Shared Permissions** | Complete modern Address Book v2 implementation plus backward-compatible legacy `/api/ab` snapshot endpoints; supports automatic enrollment into personal address books on login (`RUSTDESK_AUTO_ADD_AB`), aliases, ARGB colored tags, notes, multi-user shared address books (**Read-Only / Read-Write / Full Control**), and cross-user device group authorization. |
| **🛡️ TOTP 2FA, Scoped PATs & At-Rest Encryption** | Standard RFC 6238 TOTP two-factor authentication (native 2-step flow + **8 single-use recovery codes**); **scoped least-privilege Personal Access Tokens (`rdk_pat_...`, SHA-256 hashed + fail-closed route scope matrix)** for automation & monitoring; optional **`RUSTDESK_MASTER_KEY` at-rest envelope encryption** (domain-separated Blake2b-256 + XSalsa20-Poly1305 protecting TOTP, Webhook, OIDC, and Address Book secrets, with `rustdeck encrypt-secrets` for zero-downtime migration & key rotation); built-in brute-force rate limiting, UUID anti-tampering, and live session revocation. |
| **📊 Prometheus Metrics, Batch Ops & Availability Timeline** | Built-in **Prometheus `/metrics` exposition endpoint** (auth-protected by default via `metrics:read` PAT, `RUSTDESK_METRICS_TOKEN`, or admin session; exports fleet, connection, Web Remote, HTTP, login, and WOL metrics); **multi-select fleet batch operations** (group assignment, policy binding, offline watch, batch WOL, batch delete) plus **per-device 24h / 7d / 30d uptime percentage & status transition timelines**. |
| **🎛️ Policy Delivery (22 Options) & Live Session Kick** | Built-in **22-option** client policy templates delivered incrementally over heartbeats via `modified_at`, bindable per device or per device group (device-level overrides group-level) with automatic filtering of client-protected keys; heartbeats report live remote connections (`conns`) in real time so admins/owners can inspect sessions and issue one-click `disconnect` commands. |
| **🔔 6-Channel Real-Time Webhooks** | Supports **Generic JSON (`generic`)**, **Bark**, **Telegram**, **Feishu (Lark)**, **DingTalk**, and **WeCom** across 5 event types (incoming remote connection, user login, brute-force rate limit, watched device offline, and device back online), with one-click test notifications in the console. |
| **⚡ Wake-on-LAN (WOL) & Offline Watch** | Pure-Rust 102-byte standard UDP Magic Packet sender with automatic MAC normalization and customizable directed broadcast addresses to wake sleeping or powered-off hosts directly from the device list; enable **Offline Watch** on critical machines for 30-second background health polling and status-change alerts. |
| **📦 JSON Backup/Restore & CSV Audit Export** | Admins can export and import full JSON configuration snapshots (policies, groups, devices & WOL settings, address books/tags, webhooks—**never password hashes or tokens**; imports use idempotent transactional upsert); audit logs capture logins, remote connections, file transfers, and security alarms with database-level pagination, filtering, and **UTF-8 BOM CSV** export (opens cleanly in Excel without garbled characters). |
| **📲 Multi-Platform Setup Wizard & Mobile QR Import** | Built-in interactive **Client Setup** wizard instantly generates Windows / macOS / Linux one-click config strings, zero-config `rustdesk--<config>.exe` installer filenames, and `--config` CLI commands, alongside server-rendered offline high-contrast **`config=` SVG QR codes** for Android / iOS scanning. |
| **🎨 Modern Offline Web Console Experience** | Compile-time embedded React 19 SPA via `rust-embed` (zero CDN dependencies, instant loading on air-gapped networks); includes a **Multilingual Web Console (`简体中文 / English` with browser auto-detection & extensible typed i18n)**, zero-flash **Light / Dark / System** three-state theming, and a **`Ctrl+K` / `⌘K` global Command Palette** (jump between pages, search devices, or copy IDs). |
| **🗄️ Multi-Database & Single-Binary / Multi-Arch Docker** | Async SeaORM storage layer with zero-config embedded **SQLite (WAL)** by default and native **PostgreSQL** & **MySQL / MariaDB** support; automatic schema creation and cross-dialect migrations on startup, lossless auto-upgrade for legacy SQLite databases, built-in `migrate-data` cross-DB migration CLI, plus prebuilt single binaries and multi-arch (`amd64`/`arm64`) Docker images on GHCR. |

---

<a id="web-console"></a>
## 🖥️ Web Console Tour

`RustDeck` embeds a React 19 + TypeScript + Tailwind CSS v4 console directly at compile time—open `http://<server>:21114/` for instant, zero-CDN access:

- **Multilingual UI (`简体中文 / English`)**: Switch seamlessly between Simplified Chinese and English without reloading (available on both the login page and top bar); automatically detects your browser language on first visit, persists preferences locally, and uses an extensible strongly typed i18n dictionary.
- **Zero-Flash Three-State Theme**: Toggle **Light / Dark / System** with one click (available on the login screen and top bar); a pre-render inline script prevents white flashes, while QR code areas stay locked on pure white across themes for reliable mobile scanning.
- **`Ctrl+K` / `⌘K` Global Command Palette**: Summon from anywhere to jump to any page, fuzzy-search devices by hostname or RustDesk ID and copy IDs in one click, toggle themes, change your password, or copy the API URL.
- **Multi-Entry 2FA Access**: Reach TOTP enrollment and your 8 recovery codes directly from 3 entry points—the **Security & 2FA** sidebar link, the persistent **2FA Off / 2FA Protected** top-bar pill, and the dashboard reminder banner.

| Page | Route | Capabilities |
| --- | --- | --- |
| **Dashboard** | `/` | Online/total device stats, active database engine (`SQLite`/`PostgreSQL`/`MySQL`) & security badges, live remote connections with one-click force disconnect, quick links to recent devices |
| **Devices** | `/devices` | Online status, OS/CPU/RAM/version, one-click claim for unbound devices, owner/group/policy assignment, MAC config & **one-click WOL wake**, offline watch toggle, live connection kick, guest share links, **multi-select fleet batch ops & device uptime timelines** |
| **Address Books** | `/address-books` | Personal & shared address books (Read-Only / Read-Write / Full Control), ARGB color tag CRUD & filtering, device alias/note/password sync |
| **Device Groups** | `/groups` | Fine-grained per-member role assignment (`view_only` / `control` / `manage`), group-level session watermark enforcement, and default group policy binding |
| **Policies (Strategies)** | `/strategies` | Visual editor for 22 official client security & permission options (clipboard, file transfer, terminal, privacy mode, approval mode, auto-disconnect, IP & ID allowlists), incrementally pushed over heartbeats |
| **Security & 2FA** | `/security` | TOTP QR enrollment & deactivation, 8 single-use recovery codes, active terminal session revocation, and **scoped Personal Access Token (PAT) management** |
| **Users** | `/users` | *(Admin)* Create/edit/disable accounts, reset passwords, manage roles, view 2FA status, and perform emergency 2FA resets |
| **System & Integrations** | `/system` | *(Admin)* Configure and test 6 Webhook channels, **manage OIDC / OAuth2 SSO providers**, export full JSON snapshots & perform idempotent restore imports, one-click copy CLI ops cheat sheet |
| **Audit Logs** | `/audits` | Server-side paginated search (filter by login/connection/file/alarm type and keyword), JSON detail viewer, one-click UTF-8 BOM CSV export |
| **Web Remote & Guest Share** | `/remote/:id`, `/share/:token` | Standalone full-screen viewport & no-login guest share entry (lazy-loaded): dual-track GPU decoding (WebCodecs / Live WebM MSE), streaming File Transfer, Opus audio, Privacy Mode, auto-reconnect, Mobile Touchpad Mode, server-enforced Read-Only mode & dynamic session watermark, expiry countdown & live revoke kick |
| **Client Setup** | `/setup` | Interactive configuration generator for Windows / macOS / Linux config strings, `rustdesk--<config>.exe` filenames, `--config` commands, and mobile `config=` SVG QR codes |

---

<a id="architecture"></a>
## 🏗️ System Architecture

```mermaid
flowchart LR
    subgraph Clients["RustDesk Native Clients (Windows / macOS / Linux / Android / iOS)"]
        C1["Office Desktops / Workstations"]
        C2["Laptops / Mobile Devices"]
    end

    subgraph Browser["Browser Access"]
        WEB["Admin / Member Browser (Web Console + Web Remote Control)"]
    end

    subgraph Proxy["Optional: Public HTTPS Reverse Proxy (Caddy / Nginx :443)"]
        TLS["TLS Termination + WebSocket Upgrade + X-Forwarded-For"]
    end

    subgraph Server["RustDeck Single Binary (rustdeck · Port 21114)"]
        HTTP["Axum API + rust-embed React 19 Web Console"]
        WRC["Clean-Room Web Remote Bridge (Zero-Transcode + NaCl E2EE)"]
        KX["Optional: hbbs TCP KeyExchange Proxy"]
        BG["Background Jobs: Expiry Cleanup / Offline Watch / Webhook Dispatch"]
        DB[("SeaORM Storage: SQLite (Default) / PostgreSQL / MySQL")]
        HTTP <--> DB
        WRC <--> DB
        BG <--> DB
    end

    subgraph Relay["Optional: Self-Hosted hbbs + hbbr or Public Network"]
        HBBS["hbbs (:21115 Online Check / :21116 ID & NAT Punch)"]
        HBBR["hbbr (:21117 Relay Forwarding)"]
    end

    C1 -- "HTTP/HTTPS (Login/2FA / Address Book / Policies / Heartbeat & Kick / Audit)" --> TLS
    C2 -- "HTTP/HTTPS" --> TLS
    WEB -- "HTTPS + WSS (WebCodecs / Live WebM MSE)" --> TLS
    TLS -- "HTTP/WS :21114" --> HTTP
    HTTP --- WRC
    WRC -. "LAN Direct / hbbr Relay (NaCl E2EE)" .-> HBBR
    WRC -. "Signaling" .-> HBBS
    C1 -. "TCP/UDP :21115-21117" .-> KX
    KX -. "Plaintext Upstream" .-> HBBS
    C2 -. "TCP/UDP :21115-21117" .-> HBBS
    HBBS --- HBBR
```

> **Deployment Flexibility**: `RustDeck` runs completely standalone—pair it with your **existing `hbbs`/`hbbr`**, use **public relay servers**, or spin up the complete self-hosted stack via Docker Compose `--profile full`.

### Core API Overview

All native client endpoints handle protocol nuances faithfully, including omitted `Content-Type: application/json` request headers and empty-body `200 ""` responses on address book mutations:

| Category | Methods & Endpoints | Description |
| --- | --- | --- |
| **Auth, 2FA & SSO** | `GET /api/login-options` | Returns enabled OIDC providers (`common-oidc/[...]`, `oidc/<name>`), or `[]` when none are enabled |
| | `POST /api/oidc/auth`, `GET /api/oidc/auth-query`, `GET /api/oidc/web/start/{name}`, `GET /api/oidc/callback` | Unified PKCE (`S256`) OIDC / OAuth2 SSO endpoints for both official native RustDesk clients and Web Console |
| | `POST /api/login` | Username/password login with brute-force rate limiting; triggers native `tfa_check` 2-step flow (TOTP or recovery code) when 2FA is enabled, then issues a Bearer token and registers the device |
| | `POST /api/currentUser`, `POST /api/logout` | Fetches current user profile and backfills device ownership; terminates the session and revokes the token |
| **Telemetry, Policies & Audits** | `POST /api/sysinfo`, `POST /api/sysinfo_ver` | Reports hostname, OS user, OS, CPU, memory, and client version (with UUID anti-tampering and unbound-device gate) |
| | `POST /api/heartbeat` | Online device heartbeat; reports live remote connections (`conns`), triggers `{"sysinfo": 1}` when needed, and delivers `disconnect` commands & incremental `strategy` updates |
| | `POST /api/audit/{conn,file,alarm}`, `PUT /api/audit` | Records remote connection, file transfer, and security alarm events with note update support |
| **Groups & Accessible Peers** | `GET /api/device-group/accessible`, `GET /api/users`, `GET /api/peers` | Lists device groups accessible to the current user, visible accounts, and paginated peers |
| **Address Book v2 & v1** | `POST /api/ab/{personal,settings,shared/profiles,peers}`, `POST /api/ab/tags/{guid}` | Modern Address Book GUID, settings, shared permissions, live peer listings, and ARGB tags |
| | `POST/PUT/DELETE /api/ab/peer/*` & `/api/ab/tag/*`, `GET/POST /api/ab` | Address Book peer and tag CRUD (v2) plus legacy full-blob read/write compatibility (v1) |
| **Console & Health** | `GET /`, `GET /healthz`, `GET /metrics`, `/api/console/*` | Embedded React 19 SPA console, health check probe, Prometheus metrics endpoint, and full management APIs (overview, devices/batch/timeline/WOL/live kick, address books, groups, policies, users/2FA/sessions/PATs, webhooks, OIDC, JSON backup/restore, paginated audits, and CSV export) |

---

<a id="quick-start"></a>
## 🚀 Quick Start

### Option 1: Docker Compose One-Command Deployment (Recommended)

The built-in 3-stage `Dockerfile` builds the frontend with Node 22 and compiles a slim Rust runtime image automatically—no local Node.js or Rust toolchain required.

Clone the repository and copy the environment template (**zero hardcoded default admin credentials**—first-run setup uses a one-time Setup Token):

```bash
git clone https://github.com/DarrenLuo/rustdeck.git
cd rustdeck
cp .env.example .env
```

Choose from **4 built-in Compose profiles** (or point directly to an existing external database):

#### 1. Standalone RustDeck (Default SQLite)

Ideal when you already run `hbbs`/`hbbr` or rely on public relay servers:

```bash
docker compose up -d
```

#### 2. Full Self-Hosted Stack (RustDeck + `hbbs` + `hbbr`)

Starts `rustdeck` alongside the official open-source `hbbs` (ID/rendezvous) and `hbbr` (relay) servers:

```bash
docker compose --profile full up -d

# View the auto-generated hbbs public key (enter into clients and RUSTDESK_KEY in .env)
cat ./data/hbbs/id_ed25519.pub
```

> [!TIP]
> **Fixing `Failed to secure tcp: deadline has elapsed` on signed-in 1.4.x / 1.5.x+ clients with open-source `hbbs`**:
> Newer signed-in RustDesk clients wait on the ID server TCP port for a server-initiated `KeyExchange` handshake, which open-source `hbbs` does not send—causing an ~18s deadlock.
>
> **RustDeck includes a built-in pure-Rust `hbbs` `KeyExchange` transparent proxy** (supporting legacy v0 and transcript-bound v1 split-key encryption, anonymous plaintext passthrough, and optional same-port bidirectional UDP forwarding). Choose the topology that best fits your setup:
>
> 1. **Docker Compose unified port `21116` (zero router changes)**:
>    Remove host TCP mapping `21116:21116` from `hbbs` (keep `21116:21116/udp` and `21115:21115`), publish `21116:21116/tcp` on `rustdeck` with `./data/hbbs:/hbbs:ro`, and set:
>    ```env
>    RUSTDESK_HBBS_PROXY_ADDR=0.0.0.0:21116
>    RUSTDESK_HBBS_UPSTREAM=hbbs:21116
>    RUSTDESK_HBBS_KEY_FILE=/hbbs/id_ed25519
>    ```
>    Clients keep using standard port `21116` on both LAN and WAN with zero router changes.
> 2. **TrueNAS / existing standalone `hbbs` — Zero router changes (`rustdeck` takes over `21116/tcp+udp`)**:
>    Move your existing `hbbs` ID port internally to `21126` (keep `21115/tcp` unchanged), publish **`21116/tcp` + `21116/udp`** on `rustdeck`, mount the `hbbs` key folder (read-only at `/hbbs`, or shared at `/data`), and set:
>    ```env
>    RUSTDESK_HBBS_PROXY_ADDR=0.0.0.0:21116
>    RUSTDESK_HBBS_UPSTREAM=<hbbs-host-ip>:21126
>    RUSTDESK_HBBS_KEY_FILE=/hbbs/id_ed25519
>    RUSTDESK_HBBS_PROXY_UDP=true
>    ```
>    Your router keeps standard `21114 / 21115 / 21116(TCP+UDP) / 21117` untouched, and desktop online dots (`21115/tcp`) continue hitting `hbbs` directly.
> 3. **TrueNAS / existing standalone `hbbs` — Keep `hbbs` untouched on `21116` (split TCP/UDP on router)**:
>    Publish `21126/tcp` on `rustdeck` with `RUSTDESK_HBBS_PROXY_ADDR=0.0.0.0:21126`, `RUSTDESK_HBBS_UPSTREAM=<hbbs-host-ip>:21116`, `RUSTDESK_HBBS_KEY_FILE=/hbbs/id_ed25519` (`RUSTDESK_HBBS_PROXY_UDP=false`), then forward WAN `21116/tcp` → `rustdeck:21126/tcp` while keeping `21116/udp` → `hbbs:21116/udp`. Clients stay on standard `21116`.
> 4. **Important port note when pointing clients directly to a custom port (e.g. `your.domain:21126`)**:
>    - For any configured ID port `N`, RustDesk clients use **`N/tcp` (handshake/signaling)**, **`N/udp` (registration/heartbeat)**, and **`(N-1)/tcp` (client online green-dot queries & NAT type test)**.
>    - If clients connect directly to `21126`, you must publish both `21126/tcp` and `21126/udp` with `RUSTDESK_HBBS_PROXY_UDP=true` (login, address book, and remote sessions will all work).
>    - If you also want the desktop client's **online green dots** to light up, forward WAN **`21125/tcp`** (`21126 - 1`) directly to `hbbs:21115/tcp` on your router (`21115` is plaintext and needs no `KeyExchange` proxy; RustDeck Web Console online status uses `21114` heartbeats and is unaffected).
>
> **Real-world impact on P2P hole-punching**: Open-source `hbbs` relies on the TCP `21116` peer source IP (`socket.peer_addr()`) to coordinate classic IPv4 hole-punching. Whenever TCP `21116` passes through a user-space proxy in front of stock `hbbs` (regardless of `RUSTDESK_HBBS_PROXY_UDP`):
> - **Same-LAN connections**: remain direct over LAN (no relay).
> - **Cross-WAN classic IPv4 hole-punching**: cannot obtain clients' true public IPv4 addresses, so clients smoothly fall back after ~1s to your self-hosted `hbbr` relay (`21117/tcp`, direct and unproxied).
> - **IPv6 direct & newer WebRTC P2P**: do not depend on `hbbs`'s observed TCP source IP and can still connect P2P when both endpoints support them.

#### 3. RustDeck + Built-in PostgreSQL 16

```bash
# Set in .env first (replace password if you changed RUSTDESK_PG_PASS):
# RUSTDESK_DATABASE_URL=postgres://rustdesk:rustdesk123456@postgres:5432/rustdesk

docker compose --profile postgres up -d

# Or combine with hbbs + hbbr for the full stack:
docker compose --profile postgres --profile full up -d
```

#### 4. RustDeck + Built-in MySQL 8.4

```bash
# Set in .env first (replace password if you changed RUSTDESK_MYSQL_PASS):
# RUSTDESK_DATABASE_URL=mysql://rustdesk:rustdesk123456@mysql:3306/rustdesk

docker compose --profile mysql up -d

# Or combine with hbbs + hbbr for the full stack:
docker compose --profile mysql --profile full up -d
```

> To connect an **existing external PostgreSQL / MySQL / MariaDB** instance, simply set `RUSTDESK_DATABASE_URL` in `.env` and run `docker compose up -d` (or `--profile full`).

> **Prebuilt Images & Binaries**: GitHub Actions publishes multi-arch `linux/amd64` and `linux/arm64` images to GHCR (`ghcr.io/darrenluo/rustdeck:latest` for releases, `ghcr.io/darrenluo/rustdeck:edge` for `main` builds). Precompiled single binaries for major platforms are also available on [GitHub Releases](https://github.com/DarrenLuo/rustdeck/releases).

Verify the health endpoint once started:

```bash
curl http://127.0.0.1:21114/healthz
# Expected output: {"status":"ok"}
```

**First-Run Security Setup (No Default Credentials)**: On an empty database, RustDeck generates a high-entropy one-time **Setup Token** (preventing public-internet first-boot takeover) and prints it in startup logs:

```bash
# View the one-time Setup Token printed on first startup
docker logs rustdeck
```

Open `http://<your-server-ip>:21114/` in your browser to launch the **First-Run Setup Wizard**, enter the Setup Token from logs, and create your initial administrator account (minimum 8-character password). Once completed, the setup endpoint is permanently locked. Alternatively, initialize directly via CLI:

```bash
docker exec -it rustdeck rustdeck init-admin --user admin --password "YourStrongPassword123"
```

---

### Option 2: Local Single Binary `rustdeck` & `.env` Auto-Discovery

`rustdeck` is a fully self-contained executable with all Web Console assets and SQLite embedded. On startup, it discovers and loads `.env` **before** initializing logging and the async runtime (so setting `RUST_LOG` inside `.env` works seamlessly):

1. **`.env` Search Order** (stops at the first match; silently skipped if none exist):
   - `--env-file <path>` CLI flag or `RUSTDESK_ENV_FILE` env var (**must exist when explicitly specified**, otherwise startup exits with an error)
   - Current working directory `./.env`
   - Binary directory `<exe_dir>/.env` (convenient for direct launches, `systemd`, or scheduled tasks using absolute paths)
2. **Configuration Precedence (highest to lowest)**:
   `CLI Flags > OS Environment Variables > .env File > Built-in Defaults`
   `.env` **never overrides** an already-set OS environment variable.
3. **Run Examples**:

```bash
# Linux / macOS
cp .env.example .env
./rustdeck                # Auto-loads ./.env or <exe_dir>/.env
./rustdeck --help         # Inspect all CLI flags and ops subcommands

# Windows PowerShell
Copy-Item .env.example .env
.\target\release\rustdeck.exe
.\target\release\rustdeck.exe --help
```

---

### Option 3: Build from Source (React 19 + Rust Single Binary)

Prerequisites:
- **Node.js >= 20.19 / 22.12** (Node 22 LTS recommended, required by Vite 8)
- **Rust >= 1.94** (uses Rust `edition = "2024"` and SeaORM 2.0). SQLite is bundled, and PostgreSQL/MySQL drivers use pure-Rust async TLS—no system database development libraries required.

#### Build Production Single Binary (Frontend First, Then Rust)

Because `rust-embed` bundles `web/dist/` at compile time, **always build the frontend first on a fresh clone or after frontend changes**:

```bash
# Clone source
git clone https://github.com/DarrenLuo/rustdeck.git
cd rustdeck

# Step 1: Install frontend dependencies and build production bundle to web/dist/
cd web
npm ci
npm run build
cd ..

# Step 2: Build release single binary (embeds frontend & SQLite; no web/ folder needed at runtime)
cargo build --release --locked

# Step 3: Run the server
./target/release/rustdeck
```

#### Local Dev Mode & Automated Tests

```bash
# Terminal 1 (repo root): Run RustDeck server (build frontend once first so web/dist/ exists)
cargo run

# Terminal 2 (web/): Start Vite dev server with HMR (/api including WebSocket & /healthz proxy to 127.0.0.1:21114)
cd web && npm run dev

# Type-check & full automated test suite (unit tests + 7 domain integration suites)
cd web && npm run typecheck && cd ..
cargo test --locked
```

---

<a id="client-setup"></a>
## 📱 Client Setup Guide

### Recommended: One-Click Import via Web Console "Client Setup" Wizard

Set `RUSTDESK_ID_SERVER`, `RUSTDESK_RELAY_SERVER`, and `RUSTDESK_KEY` in `.env` (or fill them directly in the console UI), then open **Client Setup** (`/setup`) to generate:

- **Windows / macOS / Linux Desktop**:
  - One-click copyable configuration string to import under **Settings -> Network -> ID/Relay Server**;
  - Zero-config Windows installer filename `rustdesk--<config>.exe` (applies settings automatically on install);
  - Platform-specific `--config` CLI commands.
- **Android / iOS Mobile**:
  - In the RustDesk mobile app, go to **Settings -> ID/Relay Server**, tap the QR icon, and scan the offline server-rendered high-contrast **`config=` SVG QR code** for instant setup.

### Manual Configuration Steps

- **Desktop (Windows / macOS / Linux)**:
  1. Open RustDesk, go to **Settings -> Network**, and click **Unlock network settings**.
  2. Open **ID/Relay Server**:
     - **API Server**: For LAN/IP access, enter `http://<your-server-ip>:21114`; for public HTTPS, enter `https://rd.example.com` (**do not append `:21114`**—see the warning below).
     - **ID Server / Relay Server / Key** *(optional)*: If you enabled `--profile full` or run your own `hbbs`/`hbbr`, enter the host/IP and the contents of `id_ed25519.pub`. Leave blank to use public relays while managing accounts and address books via RustDeck.
  3. Click **Apply**, return to the home screen, and click **Sign In** (if 2FA is enabled, enter your 6-digit TOTP code or a recovery code when prompted).
- **Mobile (Android / iOS)**:
  1. Open the RustDesk app, go to **Settings -> ID/Relay Server**, scan the QR code or fill in API Server (plus optional ID/Relay Server & Key), and save.
  2. Sign in to immediately view your computers and synced address books.

### Two Key Protocol Mechanics

1. **ID Server Auto-Derives API Server**: When a custom `ID Server` (default port `21116`) is filled in while `API Server` is left blank, official RustDesk clients automatically subtract 2 from the port and infer `http://<id-server>:21114`. If you use **HTTPS** or deploy RustDeck separately from `hbbs`, always **set `API Server` explicitly**.
2. **Where the "Online Green Dot" Comes From**:
   - **Green dot inside the RustDesk client**: Probed directly against `hbbs` **TCP `21115`** (ensure your firewall allows `21115/tcp` when self-hosting `hbbs`).
   - **Green dot in the RustDeck Web Console**: Driven by periodic `POST /api/heartbeat` calls; a device is marked offline if no heartbeat arrives within `RUSTDESK_ONLINE_TIMEOUT_SECS` (default `90` seconds).

---

### HTTPS Reverse Proxy Configuration (Caddy & Nginx)

> [!WARNING]
> **Gotcha: Official Client `:21114` HTTPS Port-Stripping Rule**
>
> Official RustDesk clients contain a built-in rule: whenever `API Server` starts with `https://` and ends with `:21114`, the client automatically strips `:21114` and connects to standard port **443** instead. Always serve public HTTPS on **standard port 443** (e.g., `https://rd.example.com`)—never terminate HTTPS on `:21114`.

#### Caddy Example (Automatic TLS Provisioning & Renewal)

```caddyfile
rd.example.com {
    reverse_proxy 127.0.0.1:21114 {
        header_up X-Real-IP {remote_host}
        header_up X-Forwarded-For {remote_host}
    }
}
```

#### Nginx Example (with Web Remote WebSocket Support)

```nginx
map $http_upgrade $connection_upgrade {
    default upgrade;
    ''      close;
}

server {
    listen 443 ssl;
    listen [::]:443 ssl;
    http2 on;
    server_name rd.example.com;

    ssl_certificate     /etc/letsencrypt/live/rd.example.com/fullchain.pem;
    ssl_certificate_key /etc/letsencrypt/live/rd.example.com/privkey.pem;
    ssl_protocols       TLSv1.2 TLSv1.3;

    client_max_body_size 16m;

    location / {
        proxy_pass http://127.0.0.1:21114;
        proxy_http_version 1.1;
        proxy_set_header Upgrade           $http_upgrade;
        proxy_set_header Connection        $connection_upgrade;
        proxy_set_header Host              $host;
        proxy_set_header X-Real-IP         $remote_addr;
        proxy_set_header X-Forwarded-For   $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
        proxy_read_timeout 3600s;
        proxy_send_timeout 3600s;
    }
}
```

> Behind a reverse proxy, bind the Compose port mapping to `127.0.0.1:21114:21114` to block direct cleartext traffic, and set **`RUSTDESK_TRUST_PROXY=true`** in `.env` so brute-force rate limiting and audit logs record true client IPs.

### Firewall Ports Reference

| Port | Protocol | Service | Purpose |
| --- | --- | --- | --- |
| `443` | TCP | Caddy / Nginx | Recommended public HTTPS entry point for API & Web Console |
| `21114` | TCP | `rustdeck` | HTTP API & Web Console (bind to `127.0.0.1` behind a port-443 proxy in production) |
| `21115` | TCP | `hbbs` *(optional)* | NAT type test & in-client online green-dot queries |
| `21116` | TCP & UDP | `hbbs` *(optional)* | ID registration, heartbeat keepalive & TCP/UDP NAT hole punching (open both TCP and UDP) |
| `21117` | TCP | `hbbr` *(optional)* | Relay traffic forwarding when P2P hole punching fails |
| `21118` / `21119` | TCP | `hbbs` / `hbbr` *(optional)* | Bundled WebSocket ports in upstream `hbbs`/`hbbr` images (unused by RustDeck; no need to expose) |

---

<a id="webhooks-wol"></a>
## 🔔 Webhooks, ⚡ Wake-on-LAN & 📦 Backup/Export

### 1. 6-Channel Webhook Notifications

In **Notifications & Backup** (`/system`), configure multiple notification channels and click **Send Test** to verify immediately. Five subscription events are supported: `conn_incoming` (incoming remote connection), `login_success` (account sign-in), `login_rate_limited` (brute-force rate limit alert), `device_offline` (watched device went offline), and `device_online` (watched device came back online).

| Provider (`provider`) | Example `URL` | `Secret` Field Usage |
| --- | --- | --- |
| **Generic JSON (`generic`)** | `https://example.com/webhook` | Optional; sent via the `X-Webhook-Secret` header |
| **Bark (`bark`)** | `https://api.day.app/<YourDeviceKey>` | Optional; sends `{ title, body, group: "RustDeck" }` |
| **Telegram (`telegram`)** | `https://api.telegram.org/bot<TOKEN>/sendMessage` | **Required**; target `chat_id` |
| **Feishu / Lark (`feishu`)** | `https://open.feishu.cn/open-apis/bot/v2/hook/<KEY>` | Optional (sent as header) |
| **DingTalk (`dingtalk`)** | `https://oapi.dingtalk.com/robot/send?access_token=<TOKEN>` | Optional (sent as header) |
| **WeCom (`wecom`)** | `https://qyapi.weixin.qq.com/cgi-bin/webhook/send?key=<KEY>` | Optional (sent as header) |

### 2. Wake-on-LAN (WOL) & Offline Watch

- When `RustDeck` runs on the same LAN as your managed hosts (e.g., home NAS or soft router), edit any device in **Devices** to enter its `MAC Address` (formats like `AA:BB:CC:DD:EE:FF` or `AA-BB-...` are normalized automatically) and optional `WOL Broadcast` address (default `255.255.255.255:9`), then send a 102-byte UDP Magic Packet with one click.
- Enable **Offline Watch** on important devices to check online/offline transitions every 30 seconds: exceeding `RUSTDESK_ONLINE_TIMEOUT_SECS` fires a `device_offline` notification once, and reconnecting fires a `device_online` recovery alert.

### 3. Full JSON Backup/Import & Audit CSV Export

- **Configuration Snapshot**: Export `rustdeck-backup-YYYYMMDD.json` from **Notifications & Backup** (includes policies, groups, devices & WOL settings, personal/shared address books & tags, and webhooks; **never exports password hashes, TOTP secrets, or tokens**). Restores run as an idempotent transactional upsert—ideal for migrations or disaster recovery.
- **Audit CSV Export**: Filter logs by event category and keyword in **Audit Logs**, and export `rustdeck-audits.csv` with a UTF-8 BOM (up to 5,000 rows, Excel-ready with proper Unicode display).

---

<a id="multi-db"></a>
## 🗄️ Multi-Database Support & `migrate-data`

Powered by an async **SeaORM** storage layer, RustDeck ships with zero-config embedded **SQLite (WAL)** out of the box and supports **PostgreSQL** and **MySQL / MariaDB** natively. Tables and cross-dialect migrations run automatically on startup, database passwords are masked (`***`) in logs, and the Dashboard displays the active engine (`sqlite` / `postgres` / `mysql`).

### Connection String Format (`RUSTDESK_DATABASE_URL`)

When `RUSTDESK_DATABASE_URL` is unset, RustDeck falls back to `RUSTDESK_API_DB` (`./data/rustdesk.db` locally, `/data/rustdesk.db` in Docker):

| Database | Example `RUSTDESK_DATABASE_URL` | Notes |
| --- | --- | --- |
| **SQLite (Default)** | *(empty)* or `sqlite://./data/rustdesk.db?mode=rwc` | Falls back to `RUSTDESK_API_DB` when empty; supports `:memory:` / `sqlite::memory:` |
| **PostgreSQL** | `postgres://user:pass@127.0.0.1:5432/rustdesk` | PostgreSQL 14+ recommended; auto-normalizes `postgresql://` scheme |
| **MySQL / MariaDB** | `mysql://user:pass@127.0.0.1:3306/rustdesk` | MySQL 8.0+ / MariaDB 10.6+ recommended; accepts `mariadb://`, `utf8mb4` charset recommended |

> Before connecting an external PostgreSQL / MySQL / MariaDB server, create an empty database (e.g., `CREATE DATABASE rustdesk;`) and grant DDL and read/write privileges. Tune pool sizing with `RUSTDESK_DB_MAX_CONNECTIONS` (default `16`) and `RUSTDESK_DB_MIN_CONNECTIONS` (default `1`).

### Lossless Cross-Database Migration (`migrate-data`)

Upgrading from SQLite to PostgreSQL/MySQL—or moving between database engines—takes a single built-in CLI command. `migrate-data` copies **all 13 tables** inside a transaction in foreign-key topological order, preserves original primary key IDs, and resets PostgreSQL auto-increment sequences automatically:

```bash
# Losslessly migrate local SQLite data to PostgreSQL (--clear-target empties the target DB first)
./rustdeck migrate-data \
  --from sqlite://./data/rustdesk.db \
  --to postgres://rustdesk:password@127.0.0.1:5432/rustdesk \
  --clear-target
```

> **Upgrade Compatibility & Single-Node Note**: Legacy SQLite databases (`rustdesk.db` created by earlier versions) auto-upgrade safely on first boot with zero data loss. To keep heartbeat processing and login rate limiting ultra-low-latency, active connection state (`live_conns`) and brute-force sliding windows live in process memory—external databases are designed for single-instance durable persistence.

---

<a id="cli-ops"></a>
## 🛠️ Emergency CLI Operations

All CLI subcommands follow `.env` auto-discovery and also accept explicit `--db` or `--database-url` overrides:

```bash
# 0. Initialize the first administrator account on an empty database
./rustdeck init-admin --user admin --password "YourStrongPassword123" --display-name "Administrator"

# 1. Emergency password reset (immediately revokes all active tokens for that user)
./rustdeck reset-password --user admin --password "NewStrongPassword123"

# 2. Emergency TOTP 2FA reset (if both authenticator device and all 8 recovery codes are lost)
./rustdeck reset-2fa --user admin

# 3. Full lossless cross-database migration (SQLite <-> PostgreSQL <-> MySQL)
./rustdeck migrate-data \
  --from sqlite://./data/rustdesk.db \
  --to mysql://rustdesk:password@127.0.0.1:3306/rustdesk \
  --clear-target

# 4. Encrypt legacy plaintext secrets in-place or rotate RUSTDESK_MASTER_KEY
./rustdeck encrypt-secrets --master-key <new-64-hex-or-base64-key>
./rustdeck encrypt-secrets --old-key <old-key> --master-key <new-key>
```

In Docker Compose deployments, invoke directly inside the container:

```bash
docker exec -it rustdeck rustdeck init-admin --user admin --password "YourStrongPassword123"
docker exec -it rustdeck rustdeck reset-password --user admin --password "NewStrongPassword123"
docker exec -it rustdeck rustdeck reset-2fa --user admin
```

### Public Deployment Security Checklist

1. **Zero-Default First-Run Setup**: RustDeck ships with no default admin credentials. Create your initial administrator using the one-time `Setup Token` printed in startup logs (or via `rustdeck init-admin`) with a strong password.
2. **Enable TOTP 2FA & Store Recovery Codes Offline**: Bind an authenticator app via **Security & 2FA** or the top-bar status pill, and keep the 8 single-use recovery codes in a safe offline location.
3. **Terminate TLS on Port 443 & Harden Exposure**: Always place Caddy/Nginx in front on port `443`, set `RUSTDESK_TRUST_PROXY=true` (keep `false` if exposed directly), consider `RUSTDESK_ALLOW_UNBOUND_REGISTER=false` to block internet scanners from inserting unknown devices, and restrict `RUSTDESK_CORS_ORIGIN` to your console domain.
4. **Back Up Configurations, Databases & Relay Keys Regularly**: Export logical JSON snapshots from **Notifications & Backup**, and back up your database file (or `pg_dump`/`mysqldump`) along with self-hosted `hbbs` keys (`./data/hbbs/id_ed25519*`).

---

<a id="env-vars"></a>
## ⚙️ Complete Environment Variables Reference

All core settings support **CLI flags**, **OS environment variables**, and **`.env` files** (see [`.env.example`](./.env.example)), mapping 1-to-1 to the **28 core options** in `src/config.rs` (no default admin credentials exist in configuration):

| Environment Variable | CLI Flag | Default | Description |
| --- | --- | --- | --- |
| `RUSTDESK_ENV_FILE` | `--env-file` | *(auto-detect)* | Optional explicit `.env` file path (highest lookup priority; fails startup if missing) |
| `RUSTDESK_API_ADDR` | `--addr` | `0.0.0.0:21114` | HTTP bind address and port (fixed to `0.0.0.0:21114` inside Docker) |
| `RUSTDESK_API_DB` | `--db` | `./data/rustdesk.db` | SQLite database file path (used when `RUSTDESK_DATABASE_URL` is empty; `/data/rustdesk.db` in Docker) |
| `RUSTDESK_DATABASE_URL` | `--database-url` | *(unset)* | Optional multi-database connection URL (`sqlite://`, `postgres://`/`postgresql://`, `mysql://`/`mariadb://`; falls back to `RUSTDESK_API_DB` when empty) |
| `RUSTDESK_DB_MAX_CONNECTIONS` | `--db-max-connections` | `16` | Maximum database pool connections (PostgreSQL / MySQL; SQLite caps concurrency safely automatically) |
| `RUSTDESK_DB_MIN_CONNECTIONS` | `--db-min-connections` | `1` | Minimum idle connections in the database pool |
| `RUSTDESK_AUTO_ADD_AB` | `--auto-add-ab` | `true` | Automatically add devices to the user's personal address book upon login (`true` / `false`) |
| `RUSTDESK_TOKEN_TTL_DAYS` | `--token-ttl-days` | `90` | Access token lifetime in days (minimum `1`) |
| `RUSTDESK_ONLINE_TIMEOUT_SECS` | `--online-timeout-secs` | `90` | Heartbeat timeout in seconds before the Web Console marks a device offline (minimum `10`) |
| `RUSTDESK_ID_SERVER` | `--id-server` | `""` | Optional ID server host shown in the Client Setup wizard for config strings and mobile QR codes |
| `RUSTDESK_RELAY_SERVER` | `--relay-server` | `""` | Optional relay server host shown in the Client Setup wizard |
| `RUSTDESK_KEY` | `--key` | `""` | Optional self-hosted `hbbs` public key shown in the Client Setup wizard |
| `RUSTDESK_TRUST_PROXY` | `--trust-proxy` | `false` | Trust `X-Forwarded-For` / `X-Real-IP` headers (enable **only** behind a trusted Caddy/Nginx proxy) |
| `RUSTDESK_ALLOW_UNBOUND_REGISTER` | `--allow-unbound-register` | `true` | Allow unknown unbound devices to register via `/api/sysinfo` & `/api/heartbeat` (set `false` on private public deployments) |
| `RUSTDESK_AUDIT_RETENTION_DAYS` | `--audit-retention-days` | `90` | Days to retain audit logs (hourly cleanup purges expired tokens, 2FA challenges, and old audits; `0` keeps audits forever) |
| `RUSTDESK_CORS_ORIGIN` | `--cors-origin` | `*` | Allowed CORS origins (restrict to your console origin in production; comma-separated for multiple origins) |
| `RUSTDESK_MAX_BODY_BYTES` | `--max-body-bytes` | `2097152` | Maximum HTTP request body size in bytes (default `2 MiB`, minimum `65536`) |
| `RUSTDESK_HBBS_PROXY_ADDR` | `--hbbs-proxy-addr` | `""` | Optional TCP listen address for the built-in `hbbs` `KeyExchange` proxy (e.g. `0.0.0.0:21116` or `0.0.0.0:21126`; empty disables) |
| `RUSTDESK_HBBS_UPSTREAM` | `--hbbs-upstream` | `""` | Upstream open-source `hbbs` TCP address when the proxy is enabled (e.g. `hbbs:21116` or `192.168.1.10:21116`) |
| `RUSTDESK_HBBS_KEY_FILE` | `--hbbs-key-file` | `""` | Path to `hbbs` Ed25519 private key (`id_ed25519`) or its directory (e.g. `/hbbs`); auto-derives public key if `RUSTDESK_KEY` is blank |
| `RUSTDESK_HBBS_PROXY_UDP` | `--hbbs-proxy-udp` | `false` | Also transparently proxy UDP registration/heartbeat datagrams on the same port (lets RustDeck take over `21116/tcp+udp` with zero router changes; cross-WAN connections smoothly fall back to your `hbbr` relay or WebRTC) |
| `RUSTDESK_WEB_REMOTE_ENABLED` | `--web-remote-enabled` | `true` | Enable built-in browser Web Remote Control (`true` / `false`; reuses port `21114` with no extra port exposure) |
| `RUSTDESK_WEB_REMOTE_MAX_SESSIONS` | `--web-remote-max-sessions` | `32` | Maximum concurrent Web Remote Control sessions (minimum `1`, protecting low-power NAS/VPS hosts) |
| `RUSTDESK_REMOTE_WATERMARK` | `--remote-watermark` | `false` | Globally enforce tamper-resistant operator/IP/timestamp session watermarks across all Web Remote sessions (`true` / `false`; when `false`, still configurable per device group or share link) |
| `RUSTDESK_HBBS_RELAY_UPSTREAM` | `--hbbs-relay-upstream` | `""` | Optional internal `hbbr` relay address override for Web Remote (e.g. `hbbr:21117` or `192.168.1.10:21117`) when containers lack NAT hairpinning to public relay hostnames |
| `RUSTDESK_MASTER_KEY` | `--master-key` | `""` | Optional 32-byte master key (64 hex chars or Base64) to envelope-encrypt TOTP, Webhook, OIDC, and Address Book secrets at rest using XSalsa20-Poly1305 |
| `RUSTDESK_METRICS_TOKEN` | `--metrics-token` | `""` | Optional static Bearer token authorizing Prometheus `/metrics` scraping (alternatively use a PAT with `metrics:read` scope) |
| `RUSTDESK_METRICS_PUBLIC` | `--metrics-public` | `false` | Allow unauthenticated access to `/metrics` (enable only on isolated internal monitoring networks) |

### Logging & Docker Compose Auxiliary Variables

| Environment Variable | Scope | Default | Description |
| --- | --- | --- | --- |
| `RUST_LOG` | Global Runtime | `info` | Log verbosity level (`error` / `warn` / `info` / `debug` / `trace`) |
| `RUSTDESK_API_HOST_PORT` | Docker Compose | `21114` | Published host port for the RustDeck container |
| `RUSTDESK_PG_PASS` | Docker Compose (`--profile postgres`) | `rustdesk123456` | Password for the `rustdesk` user in the bundled PostgreSQL container |
| `RUSTDESK_MYSQL_PASS` | Docker Compose (`--profile mysql`) | `rustdesk123456` | Password for the `rustdesk` user in the bundled MySQL container |
| `RUSTDESK_MYSQL_ROOT_PASS` | Docker Compose (`--profile mysql`) | `root123456` | Password for the `root` user in the bundled MySQL container |

---

## 📁 Project Structure

```text
rustdeck/
├── .github/
│   ├── workflows/
│   │   ├── ci.yml              # PR/Push frontend build, Rust fmt/clippy/test & Docker smoke test
│   │   ├── release.yml         # v* tag builds 5-platform single binaries + SHA256SUMS to GitHub Releases
│   │   └── docker.yml          # Multi-arch (amd64/arm64) native build & publish to GHCR
│   ├── ISSUE_TEMPLATE/         # Bug report & feature request forms
│   ├── PULL_REQUEST_TEMPLATE.md
│   └── dependabot.yml          # Monthly Cargo / npm / Docker / Actions dependency updates
├── LICENSE                     # Full Apache License 2.0 text
├── README.md                   # Chinese documentation & deployment guide
├── README_EN.md                # English documentation & deployment guide
├── assets/
│   ├── logo.svg                # Original RustDeck geometric vector mark
│   ├── banner.svg              # Repository hero banner
│   ├── social-preview.svg      # Social Preview vector source (1280×640)
│   └── social-preview.png      # GitHub Social Preview image (1280×640)
├── Cargo.toml                  # Rust crate manifest (package & binary: rustdeck, license: Apache-2.0)
├── src/
│   ├── main.rs                 # Entry point (.env loader, CLI subcommand dispatch, server & background tasks)
│   ├── lib.rs                  # App assembly entry build_app()
│   ├── env_loader.rs           # Zero-dependency .env auto-discovery & parser
│   ├── config.rs               # clap CLI flags & 23 core environment variables
│   ├── cli.rs                  # CLI ops subcommands (init-admin / reset-password / reset-2fa / migrate-data / healthcheck)
│   ├── hbbs_proxy.rs           # Pure-Rust hbbs TCP KeyExchange (v0/v1) proxy & plaintext passthrough
│   ├── remote/                 # Clean-room Apache-2.0 Web Remote backend (Protobuf wire codec, NaCl E2EE, hbbs/hbbr bridge & session limits)
│   ├── wol.rs                  # Pure-Rust Wake-on-LAN MAC validation & Magic Packet sender
│   ├── notify.rs               # Async 6-channel Webhook dispatcher
│   ├── background.rs           # Periodic jobs (expiry cleanup + watched device offline/online polling)
│   ├── totp.rs                 # RFC 6238 TOTP verification, otpauth:// URI & 8 recovery codes
│   ├── error.rs                # Unified AppError / AppResult & HTTP error responses
│   ├── store/                  # SeaORM multi-database storage layer (SQLite / PostgreSQL / MySQL)
│   │   ├── mod.rs              # Pool management, URL normalization & auto-migration
│   │   ├── entities/           # 13 core table entity definitions
│   │   ├── migration/          # Cross-dialect schema migrations (v1/v2) & lossless legacy SQLite upgrade
│   │   ├── users.rs            # User management & bcrypt authentication
│   │   ├── sessions.rs         # Token issuance & multi-device revocation
│   │   ├── two_fa.rs           # TOTP secret enrollment, challenge tokens & recovery codes
│   │   ├── devices/            # Device registry, WOL/watch, UUID anti-tampering & heartbeat sync
│   │   ├── groups.rs           # Device groups & cross-user authorization
│   │   ├── live_conns.rs       # In-memory live remote connections & disconnect command queue
│   │   ├── addressbook/        # Personal/shared address books, peer entries & ARGB tags
│   │   ├── strategies.rs       # Policy templates, precedence resolution & protected-key filtering
│   │   ├── webhooks.rs         # Webhook channel storage
│   │   ├── backup.rs           # Logical JSON backup export/idempotent import & expiry cleanup
│   │   └── audit.rs            # Audit logging, note updates & paginated queries
│   └── api/                    # Axum HTTP routers & protocol handlers
│       ├── mod.rs              # Router wiring, security headers, trusted proxy IP, rate limits, CORS & SPA serving
│       ├── auth.rs             # Native login, 2FA 2-step flow, currentUser & logout
│       ├── device.rs           # sysinfo, heartbeat (policy push + live kick) & audit ingestion
│       ├── group.rs            # Accessible groups, users & paginated peers
│       ├── ab.rs               # Address Book v2 & legacy v1 compatibility endpoints
│       └── console/            # Full Web Console API (overview/devices/addressbook/groups/users/security/strategies/webhooks/backup/audits)
├── web/                        # React 19 + TypeScript + Vite + Tailwind CSS v4 Web Console
│   ├── index.html              # Zero-flash theme bootstrap script & inline RustDeck SVG favicon
│   ├── vite.config.ts          # Dev proxy config (/api, /healthz -> 127.0.0.1:21114)
│   └── src/
│       ├── api/                # Strongly typed REST API client
│       ├── components/         # RustDeckLogo, ThemeProvider, CommandPalette, Modal, etc.
│       ├── i18n/               # Strongly typed multilingual dictionaries (zh-CN / en-US) & language provider
│       ├── pages/              # 10 console feature pages + LoginPage + lazy-loaded full-screen RemoteSessionPage
│       ├── remote/             # Dual-track GPU decoder (WebCodecs / Live WebM MSE) & keyboard/mouse/IME mapper
│       └── utils/              # Formatting, safe SVG rendering & 22-option policy metadata
├── tests/                      # 7 domain-split integration test suites (including E2E encrypted Web Remote & RBAC tests)
├── Dockerfile                  # 3-stage production image build (Node 22 -> Rust -> slim Debian runtime)
├── docker-compose.yml          # Standalone / full / postgres / mysql Compose templates
└── .env.example                # Environment variable configuration template
```

---

## 📄 License

This project is licensed under the **[Apache License, Version 2.0](./LICENSE)**.

```text
Copyright 2026 RustDeck Contributors

Licensed under the Apache License, Version 2.0 (the "License");
you may not use this file except in compliance with the License.
You may obtain a copy of the License at

    http://www.apache.org/licenses/LICENSE-2.0
```

You are free to use, modify, distribute, or deploy this project for both commercial and non-commercial self-hosting, provided you retain the copyright notice and license text per Apache-2.0. See [LICENSE](./LICENSE) for full terms.

Have questions, bug reports, or feature ideas? Open a thread on [GitHub Issues](https://github.com/DarrenLuo/rustdeck/issues) or submit a Pull Request to help build **RustDeck** together.
