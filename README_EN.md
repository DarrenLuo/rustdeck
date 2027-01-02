<div align="center">

![RustDeck Banner](assets/banner.svg)

<br />

[![GitHub Pages](https://img.shields.io/badge/Website-RustDeck%20Pages-F97316?style=flat-square&logo=githubpages&logoColor=white)](https://darrenluo.github.io/rustdeck/)
[![CI](https://github.com/DarrenLuo/rustdeck/actions/workflows/ci.yml/badge.svg)](https://github.com/DarrenLuo/rustdeck/actions/workflows/ci.yml)
[![Docker](https://github.com/DarrenLuo/rustdeck/actions/workflows/docker.yml/badge.svg)](https://github.com/DarrenLuo/rustdeck/actions/workflows/docker.yml)
[![GitHub Release](https://img.shields.io/github/v/release/DarrenLuo/rustdeck?style=flat-square&color=0EA5E9)](https://github.com/DarrenLuo/rustdeck/releases)
[![GitHub Stars](https://img.shields.io/github/stars/DarrenLuo/rustdeck?style=flat-square&color=F59E0B)](https://github.com/DarrenLuo/rustdeck/stargazers)
[![License: Apache-2.0](https://img.shields.io/badge/License-Apache--2.0-10B981?style=flat-square)](./LICENSE)
[![Rust](https://img.shields.io/badge/Rust-1.94%2B%20%7C%20Axum%20%2B%20SeaORM%202-F97316?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![React](https://img.shields.io/badge/Frontend-React%2019%20%2B%20TypeScript-06B6D4?style=flat-square&logo=react&logoColor=white)](https://react.dev/)
[![Database](https://img.shields.io/badge/Database-SQLite%20%7C%20PostgreSQL%20%7C%20MySQL-38BDF8?style=flat-square)](#multi-db)

[简体中文](./README.md) · **English**

**Open-source, lightweight, single-binary RustDesk full-stack self-hosted control plane, built-in clean-room signaling/relay & API server**

Native compatibility with RustDesk desktop & mobile login/signaling/relay protocols · Embedded zero-dependency modern Web Console & browser Web Remote · Out-of-the-box SQLite / PostgreSQL / MySQL support

[Features](#features) · [Web Console](#web-console) · [Architecture](#architecture) · [Quick Start](#quick-start) · [Client Setup](#client-setup) · [Webhooks & WOL](#webhooks-wol) · [Multi-Database](#multi-db) · [CLI Ops](#cli-ops) · [Env Vars](#env-vars)

</div>

---

> [!IMPORTANT]
> **Independent Project & Trademark Disclaimer**
>
> **RustDeck** is an independent third-party open-source project released under the **[Apache License 2.0](./LICENSE)**. It is not affiliated with, associated with, sponsored by, or endorsed by the official RustDesk team or **Purslane Tech Pte. Ltd.**
>
> **RustDesk** is a registered trademark of **Purslane Tech Pte. Ltd.** This project interoperates strictly via publicly observable client HTTP and wire protocol interfaces. All backend services, built-in signaling/relay engines, Web Remote engine, frontend UI, database models, and visual assets are written independently from scratch — **zero source code or proprietary commercial components were copied or derived from the official AGPL-3.0 repository**.

---

## Why RustDeck?

The official open-source `hbbs` / `hbbr` servers handle **ID registration, NAT hole punching, and relay forwarding**, but do not include user accounts, cross-device address book sync, policy enforcement, or session auditing. Switching across multiple desktops, laptops, and phones often means tracking device IDs and passwords manually without centralized security governance.

**RustDeck** is built with **modular Rust (Axum) + SeaORM multi-database storage** and a **React 19 + TypeScript + Tailwind CSS Web Console**. Frontend assets are embedded directly into the single `rustdeck` binary at compile time via `rust-embed`—with zero external runtime or CDN dependencies. Run it standalone alongside your existing `hbbs`/`hbbr`, pair it with public relay servers, or deploy the entire self-hosted stack with the included Docker Compose file.

---

<a id="features"></a>
## ✨ Core Features

| Module | Highlights |
| --- | --- |
| **📡 Built-In Clean-Room Signaling Engine & Zero-Trust ACL** | **100% clean-room Apache-2.0 implementation** (opt-in via `RUSTDESK_RENDEZVOUS_ENABLED=true`, replacing external `hbbs` inside a single binary): natively serves **`21116/tcp+udp` & `21115/tcp`**, v0/v1 **`KeyExchange`** encrypted handshakes + anonymous plaintext passthrough, UDP & persistent TCP registration with `UUID_MISMATCH` protection, **true-source-IP cross-WAN IPv4 TCP & verified anti-reflection UDP hole-punching**, LAN `LocalAddr`, IPv6, bidirectional WebRTC SDP/ICE, 3-port NAT detection, and `21115` online green-dot bitmaps; enforces **`permissive` / `authenticated` / `strict`** signaling-level zero-trust ACLs (hard-blocks disabled devices, IP allowlist/denylist, RBAC validation, and **injects server-authoritative 2-bit `ControlPermissions` read-only masks directly into unmodified official desktop clients for signed-in `view_only` group members across all ACL modes**); point `RUSTDESK_RENDEZVOUS_KEY_FILE` at an existing `hbbs` `id_ed25519` key for **zero-reconfiguration migration**. |
| **🌐 Multi-`hbbr` Relay Pool, Smart Routing & Built-In Relay** | Manage multiple external `hbbr` relay nodes from the Web Console (with 30-second background TCP health/RTT prober & on-demand manual probes), supporting **Split-Horizon CIDR routing**, **per-device-group preferred relay pinning**, and deterministic weighted sticky selection (preserving `REPORTED_RELAYS` consistency); also includes an optional lightweight clean-room built-in relay engine (`RUSTDESK_BUILTIN_RELAY_ENABLED=true` on `21117/tcp` for single-container all-in-one deployment) with key validation, 30-second UUID pairing, raw bidirectional TCP forwarding, Prometheus byte/stream metrics, and live admin stream kick. |
| **🖥️ Built-In Browser Web Remote & Remote Terminal** | **100% clean-room Apache-2.0 implementation** reusing port `21114`, interoperating directly with unmodified official RustDesk desktop clients (Windows / macOS / Linux) with zero extra software on remote PCs; lightweight pure-Rust backend bridge (**zero video/audio transcoding**, ~1–2 MB RAM / <1% CPU per session, LAN direct first with automatic `hbbr` relay fallback and **`route_reason` diagnostics**); lazy-loaded frontend chunks with **dual-track hardware decoding** (ultra-low-latency **WebCodecs GPU** over HTTPS / localhost, automatic **Live WebM MSE GPU** over plain HTTP LAN); includes **native Browser Remote Terminal (`/terminal/:id`, full-duplex `@xterm/xterm` PTY bridge)**, **canvas drag-drop file upload** & **on-demand streaming File Transfer** (zero server disk staging & file audits), **bidirectional text & PNG image clipboard**, **on-demand Opus audio passthrough**, **remote Privacy Mode toggle**, **exponential-backoff auto-reconnect**, **prehash-only Remember Password**, **Mobile/Tablet Touchpad Mode & quick-key strip**, **server-enforced Read-Only mode & tamper-resistant dynamic session watermark**, **one-time / time-limited Guest Share Links (`/share/:token`, with optional passcode, max-use limits, expiry auto-disconnect & instant live revoke kick)**, multi-monitor switching, quality presets, physical scancode & local IME input, click-to-accept / 2FA, and live admin kick. |
| **🔑 OIDC / OAuth2 Enterprise SSO** | Zero-restart Admin UI supporting standard **OIDC Discovery** (Authentik, Keycloak, Authelia, Pocket ID, Casdoor, Azure AD, Google) and manual OAuth2 endpoints (e.g. GitHub); **PKCE (`S256`)** enforcement, **JIT user provisioning**, dynamic **`admin_group` role synchronization**, and stable `(provider, sub)` identity binding (username collisions never hijack unlinked local accounts); works seamlessly for **both the Web Console AND official native RustDesk desktop/mobile clients**. |
| **👥 Fine-Grained Group Roles & Team Governance** | Assign per-member device group roles: **`view_only` (server-enforced read-only viewing)**, **`control` (full remote control)**, and **`manage` (group ops: WOL wake, session kick & guest share link creation)**; enforce dynamic anti-leak session watermarks per device group or globally via env var. |
| **🔐 Native Client Login & Cross-Device Sync** | Full compatibility with official Windows / macOS / Linux / Android / iOS RustDesk client login and telemetry protocols (including native quirks such as omitted `Content-Type: application/json` headers); continuously records hostname, OS, CPU, memory, and online heartbeats so signing in on a new device syncs your fleet automatically; includes an optional pure-Rust **`hbbs` TCP `KeyExchange` transparent handshake proxy** (supporting v0/v1 encrypted handshakes and anonymous plaintext passthrough) to permanently resolve `Failed to secure tcp: deadline has elapsed` on signed-in 1.4.x/1.5.x+ clients against open-source `hbbs`. |
| **📒 Address Book v2/v1 & Shared Permissions** | Complete modern Address Book v2 implementation plus backward-compatible legacy `/api/ab` snapshot endpoints; supports automatic enrollment into personal address books on login (`RUSTDESK_AUTO_ADD_AB`), aliases, ARGB colored tags, notes, multi-user shared address books (**Read-Only / Read-Write / Full Control**), and cross-user device group authorization. |
| **🛡️ TOTP 2FA, Scoped PATs & At-Rest Encryption** | Standard RFC 6238 TOTP two-factor authentication (native 2-step flow + **8 single-use recovery codes**); **scoped least-privilege Personal Access Tokens (`rdk_pat_...`, SHA-256 hashed + fail-closed route scope matrix)** for automation & monitoring; optional **`RUSTDESK_MASTER_KEY` at-rest envelope encryption** (domain-separated Blake2b-256 + XSalsa20-Poly1305 protecting TOTP, Webhook, OIDC, and Address Book secrets, with `rustdeck encrypt-secrets` for zero-downtime migration & key rotation); built-in brute-force rate limiting, UUID anti-tampering, and live session revocation. |
| **📊 Prometheus Metrics, Batch Ops & Availability Timeline** | Built-in **Prometheus `/metrics` exposition endpoint** (auth-protected by default via `metrics:read` PAT, `RUSTDESK_METRICS_TOKEN`, or admin session; exports fleet, connection, Web Remote, HTTP, login, and WOL metrics); **multi-select fleet batch operations** (group assignment, policy binding, offline watch, batch WOL, batch delete) plus **per-device 24h / 7d / 30d uptime percentage & status transition timelines**. |
| **🎛️ Policy Delivery (24 Options) & Live Session Kick** | Built-in **24-option** client policy templates (including RustDesk 1.5.4+ Linux DRM capture `allow-drm-capture` and configurable idle API heartbeat `api-idle-heartbeat-interval-seconds` with live server timeout conflict warnings) delivered incrementally over heartbeats via `modified_at`, bindable per device or per device group (device-level overrides group-level) with automatic filtering of client-protected keys; heartbeats report live remote connections (`conns`) in real time so admins/owners can inspect sessions and issue one-click `disconnect` commands. |
| **🔔 6-Channel Real-Time Webhooks** | Supports **Generic JSON (`generic`)**, **Bark**, **Telegram**, **Feishu (Lark)**, **DingTalk**, and **WeCom** across 5 event types (incoming remote connection, user login, brute-force rate limit, watched device offline, and device back online), with one-click test notifications in the console. |
| **⚡ Wake-on-LAN (WOL) & Offline Watch** | Pure-Rust 102-byte standard UDP Magic Packet sender with automatic MAC normalization and customizable directed broadcast addresses to wake sleeping or powered-off hosts directly from the device list; enable **Offline Watch** on critical machines for 30-second background health polling and status-change alerts. |
| **📦 JSON Backup/Restore & CSV Audit Export** | Admins can export and import JSON snapshots of relay nodes, policies, groups with member roles and watermark settings, devices and WOL settings, address books, tags, and webhooks. Exports redact address book credentials, webhook URLs, and webhook secrets by default unless explicitly requested with `?include_secrets=true`. **User password hashes, TOTP secrets, and tokens are always excluded.** Imports use idempotent transactional upserts. Audit logs capture logins, remote connections, file transfers, and security alarms with database-level pagination, filtering, and **UTF-8 BOM CSV** export for Excel. |
| **📲 Multi-Platform Setup Wizard, Provisioning Scripts & QR Import** | Built-in interactive **Client Setup** wizard instantly generates Windows / macOS / Linux one-click config strings, zero-config `rustdesk--<config>.exe` installer filenames, `--config` CLI commands, **silent fleet provisioning scripts (Windows `.ps1` / macOS `.sh` / Linux `.sh` with auto-install & local-only unattended password)**, and server-rendered offline high-contrast **`config=` SVG QR codes** for Android / iOS scanning. |
| **🎨 Modern Offline Web Console & SSE Live Push** | Compile-time embedded React 19 SPA via `rust-embed` (zero CDN dependencies, instant loading on air-gapped networks); includes **real-time SSE event streaming (`/api/console/events`)**, **deterministic online-first A–Z sorting**, **direct vs. relay route diagnostics**, running version display & optional **GitHub Releases update checker (`RUSTDESK_UPDATE_CHECK`)**, **Multilingual UI (`简体中文 / English`)**, zero-flash **Light / Dark / System** theming, and a **`Ctrl+K` / `⌘K` Command Palette**. |
| **🗄️ Multi-Database & Single-Binary / Multi-Arch Docker** | Async SeaORM storage layer with zero-config embedded **SQLite (WAL)** by default and native **PostgreSQL** & **MySQL / MariaDB** support; automatic schema creation and cross-dialect migrations on startup, lossless auto-upgrade for legacy SQLite databases, built-in `migrate-data` cross-DB migration CLI, plus prebuilt single binaries and multi-arch (`amd64`/`arm64`) Docker images on GHCR. |

---

<a id="web-console"></a>
## 🖥️ Web Console Tour

`RustDeck` embeds a React 19 + TypeScript + Tailwind CSS v4 console directly at compile time—open `http://<server>:21114/` for instant, zero-CDN access:

- **Multilingual UI (`简体中文 / English`)**: Switch seamlessly between Simplified Chinese and English without reloading (available on both the login page and top bar); automatically detects your browser language on first visit, persists preferences locally, and uses an extensible strongly typed i18n dictionary.
- **Zero-Flash Three-State Theme**: Toggle **Light / Dark / System** with one click (available on the login screen and top bar); a pre-render inline script prevents white flashes, while QR code areas stay locked on pure white across themes for reliable mobile scanning.
- **SSE Live Updates & Deterministic Sorting**: Real-time device status and session updates stream over `/api/console/events`; fleet tables default to stable online-first A–Z ordering so rows never jump on refresh; admins get an optional GitHub Releases update checker (can be disabled for air-gapped networks).
- **`Ctrl+K` / `⌘K` Global Command Palette**: Summon from anywhere to jump to any page, fuzzy-search devices by hostname or RustDesk ID and copy IDs in one click, toggle themes, change your password, or copy the API URL.

| Dashboard (Dark Theme) | Dashboard (Light Theme) |
| :---: | :---: |
| ![Dashboard Dark](docs/screenshots/dashboard-dark.png) | ![Dashboard Light](docs/screenshots/dashboard-light.png) |
| **Fleet Devices (Online-First Stable Sort)** | **Client Setup Wizard & Offline SVG QR** |
| ![Devices Fleet](docs/screenshots/devices-dark.png) | ![Client Setup Wizard](docs/screenshots/setup-dark.png) |

| Page | Route | Capabilities |
| --- | --- | --- |
| **Dashboard** | `/` | Online/total device stats, active database engine (`SQLite`/`PostgreSQL`/`MySQL`) & security badges, live remote connections with one-click force disconnect, quick links to recent devices |
| **Devices** | `/devices` | Online status, OS/CPU/RAM/version, one-click claim for unbound devices, owner/group/policy assignment, MAC config & **one-click WOL wake**, offline watch toggle, live connection kick, guest share links, **multi-select fleet batch ops & device uptime timelines** |
| **Address Books** | `/address-books` | Personal & shared address books (Read-Only / Read-Write / Full Control), ARGB color tag CRUD & filtering, device alias/note/password sync |
| **Device Groups** | `/groups` | Fine-grained per-member role assignment (`view_only` / `control` / `manage`), group-level session watermark enforcement, default group policy binding, and **preferred relay node pinning** |
| **Policies (Strategies)** | `/strategies` | Visual editor for 24 official client security & permission options (clipboard, file transfer, terminal, privacy mode, Linux DRM capture, idle API heartbeat interval, approval mode, auto-disconnect, IP & ID allowlists), incrementally pushed over heartbeats |
| **Security & 2FA** | `/security` | TOTP QR enrollment & deactivation, 8 single-use recovery codes, active terminal session revocation, and **scoped Personal Access Token (PAT) management** |
| **Users** | `/users` | *(Admin)* Create/edit/disable accounts, reset passwords, manage roles, view 2FA status, and perform emergency 2FA resets |
| **System & Integrations** | `/system` | *(Admin)* **Live built-in Signaling & Relay status, active relay stream monitoring with one-click Kick, multi-`hbbr` Relay Pool CRUD & manual probe**, 6 Webhook channels, **OIDC / OAuth2 SSO providers**, full JSON snapshots & idempotent restore imports, one-click copy CLI ops cheat sheet |
| **Audit Logs** | `/audits` | Server-side paginated search (filter by login/connection/file/alarm type and keyword), JSON detail viewer, one-click UTF-8 BOM CSV export |
| **Web Remote, Terminal & Share** | `/remote/:id`, `/terminal/:id`, `/share/:token` | Standalone full-screen desktop control, **native Browser Remote Terminal (`@xterm/xterm`)** & no-login guest share entry (lazy-loaded): dual-track GPU decoding (WebCodecs / Live WebM MSE), **canvas drag-drop upload** & streaming File Transfer, **bidirectional PNG image clipboard**, Opus audio, Privacy Mode, route diagnostics, auto-reconnect, Mobile Touchpad Mode, server-enforced Read-Only mode & dynamic watermark |
| **Client Setup** | `/setup` | Interactive configuration generator for Windows / macOS / Linux config strings, **silent fleet provisioning scripts (`.ps1`/`.sh`)**, `rustdesk--<config>.exe` filenames, `--config` commands, and mobile `config=` SVG QR codes |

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

    subgraph Server["RustDeck Single Binary (rustdeck · 21114 / optional 21115-21117)"]
        HTTP["Axum API + rust-embed React 19 Web Console (:21114)"]
        WRC["Clean-Room Web Remote Bridge (Zero-Transcode + NaCl E2EE)"]
        RDV["Optional: Built-In Signaling Engine (:21115 / :21116 TCP+UDP · ACL / Sticky Routing)"]
        BRL["Optional: Built-In Relay Engine (:21117 TCP · Metrics / Live Kick)"]
        BG["Background Jobs: Expiry Cleanup / Offline Watch / 30s Relay Prober / Webhooks"]
        DB[("SeaORM Storage: SQLite (Default) / PostgreSQL / MySQL")]
        HTTP <--> DB
        WRC <--> DB
        RDV <--> DB
        BG <--> DB
    end

    subgraph Relay["Optional: Multi-hbbr Relay Pool or Legacy External hbbs"]
        HBBR["External hbbr Relay Pool (:21117 · CIDR / Group Smart Routing)"]
    end

    C1 -- "HTTP/HTTPS (Login/2FA/SSO / Address Book / Policies / Heartbeat & Kick / Audit)" --> TLS
    C2 -- "HTTP/HTTPS" --> TLS
    WEB -- "HTTPS + WSS (WebCodecs / Live WebM MSE)" --> TLS
    TLS -- "HTTP/WS :21114" --> HTTP
    HTTP --- WRC
    C1 -. "TCP/UDP :21115-21116 (v0/v1 KeyExchange & True-IP P2P Punch)" .-> RDV
    C2 -. "TCP/UDP :21115-21116" .-> RDV
    C1 -. "TCP :21117 (Relay Fallback)" .-> BRL
    C2 -. "TCP :21117 (Relay Pool)" .-> HBBR
    WRC -. "LAN Direct / Built-In or External hbbr Relay" .-> BRL
    WRC -. "Signaling" .-> RDV
```

> **Deployment Flexibility**: `RustDeck` adapts cleanly to 3 topologies — **① Single-Container All-in-One** (`docker-compose.builtin.yml`: zero external `hbbs`/`hbbr`, all ports + zero-trust signaling ACL + full true-source-IP P2P hole-punching in one binary), **② Built-in Signaling + Multi-`hbbr` Relay Pool** (high-throughput enterprise fleets), or **③ Control Plane / API Only** alongside existing `hbbs`/`hbbr` or public relays.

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

Choose from **5 built-in Compose deployment options** (or point directly to an existing external database):

#### 1. Single-Container All-in-One (Recommended — Zero External `hbbs`/`hbbr`)

Runs everything inside a single `rustdeck` container: `21114` (API / Web Console / Web Remote), `21115` (NAT test & online dots), `21116/tcp+udp` (built-in clean-room signaling with v0/v1 `KeyExchange`, true-IP cross-WAN hole-punching, WebRTC SDP/ICE & zero-trust ACL), and `21117/tcp` (built-in lightweight relay, optionally combined with a managed multi-`hbbr` pool):

```bash
docker compose -f docker-compose.yml -f docker-compose.builtin.yml up -d

# View the auto-generated Ed25519 public key (stored in the rustdeck_data volume by default)
docker exec rustdeck cat /data/id_ed25519.pub

# Combine with bundled PostgreSQL or MySQL if needed:
# docker compose -f docker-compose.yml -f docker-compose.builtin.yml --profile postgres up -d
```

> [!TIP]
> **Migrating from `hbbs`** requires **no client-side changes**. Before the first start, copy `id_ed25519` and `id_ed25519.pub` from `hbbs` to the root of the `rustdeck_data` volume or the host directory specified by `RUSTDESK_DATA_VOLUME`. Both mount at `/data` in the container. Make sure the container user can read the keys.

> [!NOTE]
> **Non-Root Security & Named Volume Migration**: The container runs as non-root **`10001:10001`** by default (with `no-new-privileges:true`), and `docker-compose.yml` uses the named volume **`rustdeck_data:/data`** by default so fresh Linux installs never fail on root-owned bind-mount directories.
> - **Upgrading from an older `./data:/data` bind mount** requires stopping the service before migrating `rustdesk.db*` and `id_ed25519*` to the new volume or directory. To keep a dedicated RustDeck directory, set `RUSTDESK_DATA_VOLUME=./data` in `.env` and ensure the container user has read and write access. Keep PostgreSQL and MySQL data separate.
> - **Changing the UID/GID** leaves the default volume owned by `10001:10001`. On TrueNAS SCALE, create a dedicated dataset and run `chown -R 568:568 /mnt/tank/rustdeck-data` for the `apps` user. Set `RUSTDESK_UID=568`, `RUSTDESK_GID=568`, and `RUSTDESK_DATA_VOLUME=/mnt/tank/rustdeck-data` together in `.env`. Replace `tank` with your pool name.

#### 2. Standalone Control Plane (Default SQLite)

Ideal when you already run `hbbs`/`hbbr` or rely on public relay servers:

```bash
docker compose up -d
```

#### 3. Legacy External Stack (RustDeck + External `hbbs` + `hbbr`)

Starts `rustdeck` alongside the official open-source `hbbs` (ID/rendezvous) and `hbbr` (relay) containers:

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

#### 4. RustDeck + Built-in PostgreSQL 16

```bash
# Set a unique strong password in .env first (no default password; e.g. `openssl rand -hex 32`):
# POSTGRES_PASSWORD=<strong-password>
# RUSTDESK_DATABASE_URL=postgres://rustdesk:<strong-password>@postgres:5432/rustdesk

docker compose --profile postgres up -d

# Single-container All-in-One + PostgreSQL (recommended):
docker compose -f docker-compose.yml -f docker-compose.builtin.yml --profile postgres up -d

# Or combine with external hbbs + hbbr:
docker compose --profile postgres --profile full up -d
```

#### 5. RustDeck + Built-in MySQL 8.4

```bash
# Set unique strong passwords in .env first (no default passwords):
# MYSQL_ROOT_PASSWORD=<strong-root-password>
# MYSQL_PASSWORD=<strong-app-password>
# RUSTDESK_DATABASE_URL=mysql://rustdesk:<strong-app-password>@mysql:3306/rustdesk

docker compose --profile mysql up -d

# Single-container All-in-One + MySQL (recommended):
docker compose -f docker-compose.yml -f docker-compose.builtin.yml --profile mysql up -d

# Or combine with external hbbs + hbbr:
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
- Vite 8 builds support Node.js 20.19+ (20.x) or 22.12+. Use **Node.js >= 22.12** for `npm run test:unit`, which uses `--experimental-strip-types`.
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

# From the repo root, run type checks, frontend and Rust unit tests, and 11 domain integration suites
cd web && npm run typecheck && npm run test:unit && cd ..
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

> [!TIP]
> **HomeLab / Residential Broadband (No Port 80/443) & Ready-to-Use Templates**: See the dedicated **[HomeLab HTTPS Reverse Proxy Guide (`docs/https-reverse-proxy.md`)](./docs/https-reverse-proxy.md)** (covering Cloudflare DNS-01 certificates, Nginx Proxy Manager Plus, Caddy, Synology DSM, 1Panel, and WebSocket/SSE unbuffered proxy tuning) and ready-to-deploy templates under **[`deploy/`](./deploy/)** (TrueNAS SCALE, Caddy All-in-One, and 1Panel).

> [!WARNING]
> **Gotcha: Official Client `:21114` HTTPS Port-Stripping Rule**
>
> Official RustDesk clients contain a built-in rule: whenever `API Server` starts with `https://` and ends with `:21114`, the client automatically strips `:21114` and connects to standard port **443** instead. Always serve public HTTPS on **standard port 443** (e.g., `https://rd.example.com`)—never terminate HTTPS on `:21114`.

#### Caddy Example (Automatic TLS Provisioning & Renewal)

```caddyfile
rd.example.com {
    reverse_proxy 127.0.0.1:21114 {
        flush_interval -1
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

    client_max_body_size 32m;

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

> For a proxy running on the host, set `RUSTDESK_API_HOST_PORT=127.0.0.1:21114` in `.env` to bind port `21114` to loopback. Once only the trusted proxy can reach it, set **`RUSTDESK_TRUST_PROXY=true`** and `RUSTDESK_PUBLIC_URL=https://rd.example.com` using your actual public origin.

### Firewall Ports Reference

| Port | Protocol | Service | Purpose |
| --- | --- | --- | --- |
| `443` | TCP | Caddy / Nginx | Recommended public HTTPS entry point for API & Web Console |
| `21114` | TCP | `rustdeck` | HTTP API, Web Console & Built-in Web Remote (bind to `127.0.0.1` behind a port-443 proxy in production) |
| `21115` | TCP | `rustdeck` *(built-in)* / `hbbs` *(external)* | NAT type test & in-client online green-dot queries |
| `21116` | TCP & UDP | `rustdeck` *(built-in)* / `hbbs` *(external)* | ID registration, heartbeat keepalive, `KeyExchange` & TCP/UDP NAT hole punching (open both TCP and UDP) |
| `21117` | TCP | `rustdeck` *(built-in)* / `hbbr` *(external)* | Relay traffic forwarding when P2P hole punching fails (or connect multiple external `hbbr` pool nodes) |
| `21118` / `21119` | TCP | External `hbbs` / `hbbr` only | Bundled WebSocket ports in upstream images (unused by RustDeck built-in mode and Web Remote; no need to expose) |

---

<a id="webhooks-wol"></a>
## 🔔 Webhooks, ⚡ Wake-on-LAN & 📦 Backup/Export

### 1. 6-Channel Webhook Notifications

In **System & Integrations** (`/system`), configure multiple notification channels and click **Send Test** to verify immediately. Five subscription events are supported: `conn_incoming` (incoming remote connection), `login_success` (account sign-in), `login_rate_limited` (brute-force rate limit alert), `device_offline` (watched device went offline), and `device_online` (watched device came back online).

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

- **Configuration Snapshot**: Export `rustdeck-backup-YYYYMMDD.json` from **System & Integrations** (`/system`) (includes relay pool nodes, policies, groups with member roles & watermark flags, devices & WOL settings, personal/shared address books & tags, and webhooks; **never exports user password hashes, TOTP secrets, or tokens**). Restores run as an idempotent transactional upsert—ideal for migrations or disaster recovery.
  > [!WARNING]
  > Exports redact address book credentials, webhook URLs, and webhook secrets by default. Only an explicit `GET /api/console/backup/export?include_secrets=true` includes these values, with saved device passwords and webhook secrets in plaintext. Encrypt these snapshots and store them offline.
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

Upgrading from SQLite to PostgreSQL/MySQL—or moving between database engines—takes a single built-in CLI command. `migrate-data` copies **all 20 tables** inside a transaction in foreign-key topological order, preserves original primary key IDs, and resets PostgreSQL auto-increment sequences automatically:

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
# 0. Initialize the first administrator account (prefer --password-stdin to keep secrets out of process argv)
printf '%s\n' '<your-strong-password>' | ./rustdeck init-admin --user admin --password-stdin --display-name "Administrator"

# 1. Emergency password reset (revokes all active tokens and pending 2FA challenges for that user)
printf '%s\n' '<new-strong-password>' | ./rustdeck reset-password --user admin --password-stdin

# 2. Emergency TOTP 2FA reset (if both authenticator device and all 8 recovery codes are lost)
./rustdeck reset-2fa --user admin

# 3. Full lossless cross-database migration (validates SQLite source read-only; --clear-target refuses empty sources by default)
./rustdeck migrate-data \
  --from sqlite://./data/rustdesk.db \
  --to mysql://rustdesk:password@127.0.0.1:3306/rustdesk \
  --clear-target

# 4. Encrypt legacy plaintext secrets or rotate RUSTDESK_MASTER_KEY during a brief stop-write window
#    (omitting a new master key refuses silent plaintext decryption unless --allow-plaintext-decrypt is passed)
./rustdeck encrypt-secrets --master-key <new-64-hex-or-base64-key>
printf '%s\n' '<old-key>' | ./rustdeck encrypt-secrets --old-key-stdin --master-key <new-key>
```

In Docker Compose deployments, invoke directly inside the container:

```bash
printf '%s\n' '<your-strong-password>' | docker exec -i rustdeck rustdeck init-admin --user admin --password-stdin
printf '%s\n' '<new-strong-password>' | docker exec -i rustdeck rustdeck reset-password --user admin --password-stdin
docker exec -it rustdeck rustdeck reset-2fa --user admin
```

### Public Deployment Security Checklist

1. **Zero-Default First-Run Setup**: RustDeck ships with no default admin credentials. Create your initial administrator using the one-time `Setup Token` printed in startup logs (or via `rustdeck init-admin --password-stdin`) with a strong password.
2. **Enable TOTP 2FA & Store Recovery Codes Offline**: Bind an authenticator app via **Security & 2FA** or the top-bar status pill, and keep the 8 single-use recovery codes in a safe offline location.
3. **Terminate TLS on Port 443 & Harden Exposure**: Always place Caddy/Nginx in front on port `443`, set `RUSTDESK_TRUST_PROXY=true` (keep `false` if exposed directly) and `RUSTDESK_PUBLIC_URL=https://rd.example.com` (pins the canonical OIDC `redirect_uri`), and consider `RUSTDESK_ALLOW_UNBOUND_REGISTER=false` to block internet scanners from inserting unknown devices. `RUSTDESK_CORS_ORIGIN` defaults to same-origin only, and outbound Webhook/OIDC requests block loopback, link-local, and cloud metadata IPs by default while allowing LAN RFC1918 services and honoring `HTTP_PROXY`/`HTTPS_PROXY` (set `RUSTDESK_ALLOW_PRIVATE_OUTBOUND=true` only when integrating with co-located `localhost` IdPs/webhooks).
4. **Back up configurations, databases, and signaling keys regularly**. JSON snapshots from **System & Integrations** redact secrets by default. Encrypt any export that explicitly requests credentials with `?include_secrets=true`. Back up your database file (or use `pg_dump`/`mysqldump`) along with Ed25519 signaling keys (`/data/id_ed25519*` in the container for built-in mode, or `./data/hbbs/id_ed25519*` for external `hbbs`).
5. **Run as a non-root user**. The container defaults to UID/GID `10001:10001`. When overriding `RUSTDESK_UID` and `RUSTDESK_GID`, set `RUSTDESK_DATA_VOLUME` to a dedicated host directory writable by that user.

---

<a id="env-vars"></a>
## ⚙️ Complete Environment Variables Reference

All core settings support **CLI flags**, **OS environment variables**, and **`.env` files** (see [`.env.example`](./.env.example)), mapping 1-to-1 to the **44 core options** in `src/config.rs` (no default admin credentials exist, and secret-bearing flags set `hide_env_values` so `--help` never leaks live secrets):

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
| `RUSTDESK_KEY` | `--key` | `""` | Optional Ed25519 public key shown in the Client Setup wizard (auto-derived from `RUSTDESK_RENDEZVOUS_KEY_FILE` or `RUSTDESK_HBBS_KEY_FILE` when left blank) |
| `RUSTDESK_TRUST_PROXY` | `--trust-proxy` | `false` | Trust `X-Forwarded-For` / `X-Real-IP` headers (enable **only** behind a trusted Caddy/Nginx proxy) |
| `RUSTDESK_ALLOW_UNBOUND_REGISTER` | `--allow-unbound-register` | `true` | Allow unknown unbound devices to register via `/api/sysinfo` & `/api/heartbeat` (set `false` on private public deployments) |
| `RUSTDESK_AUDIT_RETENTION_DAYS` | `--audit-retention-days` | `90` | Days to retain audit logs (hourly cleanup purges expired tokens, 2FA challenges, and old audits; `0` keeps audits forever) |
| `RUSTDESK_CORS_ORIGIN` | `--cors-origin` | `""` | Allowed CORS origins (empty = same-origin only by default; set explicitly to comma-separated origins or `*` if needed) |
| `RUSTDESK_PUBLIC_URL` | `--public-url` | `""` | Optional canonical public origin (e.g. `https://rd.example.com`); pins OIDC `redirect_uri` against untrusted `Host` / `apiDomain` values |
| `RUSTDESK_ALLOW_PRIVATE_OUTBOUND` | `--allow-private-outbound` | `false` | Allow outbound Webhook and OIDC HTTP requests to loopback/link-local IPs (`false` blocks loopback & cloud metadata while allowing LAN RFC1918 services and honoring HTTP proxies; set `true` only for co-located `localhost` services) |
| `RUSTDESK_MAX_BODY_BYTES` | `--max-body-bytes` | `2097152` | Maximum HTTP request body size in bytes (default `2 MiB`, minimum `65536`) |
| `RUSTDESK_RENDEZVOUS_ENABLED` | `--rendezvous-enabled` | `false` | Enable the built-in clean-room Rendezvous signaling engine (replaces external `hbbs`; mutually exclusive with `RUSTDESK_HBBS_PROXY_ADDR`) |
| `RUSTDESK_RENDEZVOUS_ADDR` | `--rendezvous-addr` | `0.0.0.0:21116` | Listen address for built-in Rendezvous TCP + UDP signaling (standard port `21116`) |
| `RUSTDESK_RENDEZVOUS_NAT_PORT` | `--rendezvous-nat-port` | `0` | TCP port for NAT-type test & online green-dot queries (`0` = auto `rendezvous_port - 1`, i.e. `21115`) |
| `RUSTDESK_RENDEZVOUS_KEY_FILE` | `--rendezvous-key-file` | `./data/id_ed25519` | Ed25519 key file or directory (reuses an existing `hbbs` key for zero-reconfig migration, or auto-generates a compliant keypair) |
| `RUSTDESK_RENDEZVOUS_REQUIRE_KEY` | `--rendezvous-require-key` | `true` | Require clients to present the matching Ed25519 public key (`licence_key`) during signaling & built-in relay |
| `RUSTDESK_RENDEZVOUS_ACL_MODE` | `--rendezvous-acl-mode` | `permissive` | Signaling ACL mode: `permissive` (key/IP/disabled-device block), `authenticated` (valid login session required), or `strict` (full RBAC allowlist); signed-in `view_only` group members receive server-authoritative 2-bit read-only `ControlPermissions` masks in all modes |
| `RUSTDESK_RENDEZVOUS_LAN_CIDRS` | `--rendezvous-lan-cidrs` | `""` | Optional comma-separated LAN CIDRs for split-horizon intranet relay selection (e.g. `10.0.0.0/8,192.168.0.0/16`) |
| `RUSTDESK_RENDEZVOUS_ALWAYS_RELAY` | `--rendezvous-always-relay` | `false` | Force all mediated connections through relays instead of P2P hole-punching |
| `RUSTDESK_RENDEZVOUS_IP_ALLOWLIST` | `--rendezvous-ip-allowlist` | `""` | Optional comma-separated IP/CIDR allowlist for built-in signaling (empty allows all) |
| `RUSTDESK_RENDEZVOUS_IP_DENYLIST` | `--rendezvous-ip-denylist` | `""` | Optional comma-separated IP/CIDR denylist for built-in signaling |
| `RUSTDESK_BUILTIN_RELAY_ENABLED` | `--builtin-relay-enabled` | `false` | Enable the built-in lightweight clean-room Relay engine (single-container `hbbr` replacement on TCP `21117`) |
| `RUSTDESK_BUILTIN_RELAY_ADDR` | `--builtin-relay-addr` | `0.0.0.0:21117` | Listen address for the built-in Relay TCP server |
| `RUSTDESK_BUILTIN_RELAY_PUBLIC_HOST` | `--builtin-relay-public-host` | `""` | Optional advertised `host:port` for the built-in Relay (falls back to `RUSTDESK_RELAY_SERVER` / `RUSTDESK_ID_SERVER`) |
| `RUSTDESK_HBBS_PROXY_ADDR` | `--hbbs-proxy-addr` | `""` | Optional TCP listen address for the legacy external-`hbbs` `KeyExchange` proxy (mutually exclusive with built-in Rendezvous; empty disables) |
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
| `RUSTDESK_UPDATE_CHECK` | `--update-check` | `true` | Allow the backend to check GitHub Releases for newer versions for admins (set `false` on air-gapped networks to disable outbound checks) |

### Logging & Docker Compose Auxiliary Variables

| Environment Variable | Scope | Default | Description |
| --- | --- | --- | --- |
| `RUST_LOG` | Global Runtime | `info` | Log verbosity level (`error` / `warn` / `info` / `debug` / `trace`) |
| `RUSTDESK_UID` / `RUSTDESK_GID` | Docker Compose | `10001` | Non-root container UID / GID (set to `568` on TrueNAS SCALE to match the built-in `apps` user) |
| `RUSTDESK_DATA_VOLUME` | Docker Compose (default, built-in, Caddy) | `rustdeck_data` | Named volume or host directory mounted at `/data`. For a custom UID/GID, specify a directory writable by that user. |
| `RUSTDESK_API_HOST_PORT` | Docker Compose | `21114` | Published host port for the RustDeck API & Web Console |
| `RUSTDESK_NAT_HOST_PORT` | Docker Compose (`builtin`) | `21115` | Published host port for built-in NAT test & online green dots |
| `RUSTDESK_RENDEZVOUS_HOST_PORT` | Docker Compose (`builtin`) | `21116` | Published host port (TCP + UDP) for built-in signaling |
| `RUSTDESK_RELAY_HOST_PORT` | Docker Compose (`builtin`) | `21117` | Published host port for built-in relay |
| `POSTGRES_PASSWORD` | Docker Compose (`--profile postgres`) | *(empty / required)* | Password for the `rustdesk` user in the bundled PostgreSQL container (no weak default; falls back to legacy `RUSTDESK_PG_PASS` if set) |
| `MYSQL_PASSWORD` | Docker Compose (`--profile mysql`) | *(empty / required)* | Password for the `rustdesk` user in the bundled MySQL container (no weak default; falls back to legacy `RUSTDESK_MYSQL_PASS` if set) |
| `MYSQL_ROOT_PASSWORD` | Docker Compose (`--profile mysql`) | *(empty / required)* | Password for the `root` user in the bundled MySQL container (no weak default; falls back to legacy `RUSTDESK_MYSQL_ROOT_PASS` if set) |

---

## 📁 Project Structure

```text
rustdeck/
├── .github/
│   ├── workflows/
│   │   ├── ci.yml              # PR/Push frontend build, Rust fmt/clippy/test, real PostgreSQL 16 + MySQL 8.4 compat, Playwright E2E & Docker smoke test
│   │   ├── pages.yml           # Auto-deploy bilingual docs/ site to GitHub Pages
│   │   ├── release.yml         # v* tag builds 5-platform single binaries + SHA256SUMS to GitHub Releases
│   │   └── docker.yml          # Multi-arch (amd64/arm64) native build & publish to GHCR (auto-skips docs-only pushes)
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
├── deploy/                     # Ready-to-use TrueNAS SCALE / Caddy HTTPS / 1Panel Compose templates
├── docs/                       # Bilingual GitHub Pages site, live screenshots & HomeLab HTTPS proxy guide
├── Cargo.toml                  # Rust crate manifest (package & binary: rustdeck, license: Apache-2.0)
├── src/
│   ├── main.rs                 # Entry point (.env loader, CLI subcommand dispatch, server & background tasks)
│   ├── lib.rs                  # App assembly entry build_app()
│   ├── env_loader.rs           # Zero-dependency .env auto-discovery & parser
│   ├── config.rs               # clap CLI flags & full environment variable definitions (including built-in signaling & relay)
│   ├── events.rs               # RBAC-safe Console SSE broadcast hub
│   ├── cli.rs                  # CLI ops subcommands (init-admin / reset-password / reset-2fa / encrypt-secrets / migrate-data / healthcheck)
│   ├── hbbs_proxy.rs           # Pure-Rust KeyExchange (v0/v1) stream primitives & optional external-hbbs proxy
│   ├── rendezvous/             # Clean-room Apache-2.0 built-in signaling engine (wire codec, Ed25519 keys, ACL/read-only mask, sticky routing, 21115/21116 servers)
│   ├── relay/                  # Clean-room Apache-2.0 built-in lightweight relay engine (21117/tcp pairing/forwarding, byte metrics, live kick)
│   ├── remote/                 # Clean-room Apache-2.0 Web Remote & Remote Terminal backend (Protobuf wire codec, NaCl E2EE, PTY bridge & session limits)
│   ├── wol.rs                  # Pure-Rust Wake-on-LAN MAC validation & Magic Packet sender
│   ├── notify.rs               # Async 6-channel Webhook dispatcher
│   ├── background.rs           # Periodic jobs (expiry cleanup + watched device offline/online polling)
│   ├── totp.rs                 # RFC 6238 TOTP verification, otpauth:// URI & 8 recovery codes
│   ├── error.rs                # Unified AppError / AppResult & HTTP error responses
│   ├── store/                  # SeaORM multi-database storage layer (SQLite / PostgreSQL / MySQL)
│   │   ├── mod.rs              # Pool management, URL normalization & auto-migration
│   │   ├── entities/           # 20 core table entity definitions (including rendezvous_peers, relay_nodes, etc.)
│   │   ├── migration/          # Cross-dialect schema migrations (v1–v7) & lossless legacy SQLite upgrade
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
│   ├── e2e/                    # Playwright end-to-end browser smoke test suite
│   └── src/
│       ├── api/                # Strongly typed REST API & SSE client
│       ├── components/         # RustDeckLogo, ThemeProvider, CommandPalette, Modal, etc.
│       ├── i18n/               # Strongly typed multilingual dictionaries (zh-CN / en-US) & language provider
│       ├── pages/              # 10 console feature pages + FirstRunSetupPage / LoginPage / GuestSharePage + lazy-loaded RemoteSessionPage & TerminalSessionPage
│       ├── remote/             # Dual-track GPU decoder (WebCodecs / Live WebM MSE) & keyboard/mouse/IME mapper
│       └── utils/              # Formatting, safe SVG rendering & 24-option policy metadata
├── tests/                      # 11 domain-split integration test suites (incl. E2E built-in signaling/ACL/relay, Web Remote, SSE/Terminal RBAC & PostgreSQL/MySQL compat)
├── Dockerfile                  # 3-stage production image build (Node 22 -> Rust -> slim Debian runtime)
├── docker-compose.yml          # Standalone / full / postgres / mysql Compose templates
├── docker-compose.builtin.yml  # Single-container All-in-One (API + Built-in Signaling + Built-in Relay) Compose overlay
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
