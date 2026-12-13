/* ==========================================================================
   RustDeck GitHub Pages: Bilingual i18n, Theme, Accessible Tabs & Live Meta
   ========================================================================== */

(function () {
  "use strict";

  const THEME_KEY = "rustdeck_pages_theme";
  const LANG_KEY = "rustdeck_pages_lang";
  const GH_CACHE_KEY = "rustdeck_pages_gh_meta_v2";
  const GH_CACHE_TTL_MS = 10 * 60 * 1000;

  const STAGE_URLS = {
    "dash-dark": "https://rustdeck.example.com/",
    "dash-light": "https://rustdeck.example.com/?theme=light",
    devices: "https://rustdeck.example.com/devices",
    setup: "https://rustdeck.example.com/setup",
  };

  const I18N = {
    "zh-CN": {
      "meta.title": "RustDeck · 单二进制开源 RustDesk 自托管控制平面",
      "meta.desc":
        "RustDeck 是 Apache-2.0 开源、单二进制的 RustDesk 自托管控制平面，内置净室信令与中继引擎、浏览器 GPU 远控、OIDC SSO、TOTP 2FA、地址簿与多数据库支持。",
      "nav.skip": "跳至正文内容",
      "nav.features": "核心特性",
      "nav.architecture": "系统架构",
      "nav.compare": "能力对比",
      "nav.deploy": "快速部署",
      "nav.faq": "常见问题",
      "nav.github": "访问 GitHub 仓库",
      "hero.title": "单二进制自托管 RustDesk 全栈控制平面",
      "hero.subtitle":
        "内置净室信令与中继引擎、浏览器 GPU 远控、OIDC 单点登录与 2FA，原生兼容全平台官方客户端。",
      "hero.ctaDeploy": "一分钟部署 RustDeck",
      "screens.tabDashDark": "总览深色",
      "screens.tabDashLight": "总览浅色",
      "screens.tabDevices": "设备机群",
      "screens.tabSetup": "客户端接入",
      "screens.capDashDark":
        "总览仪表盘深色主题：一体式遥测指标带、活跃远控会话强踢、实时 SSE 状态与版本检测。",
      "screens.capDashLight":
        "总览仪表盘浅色主题：建筑银纸明快高对比界面，支持浅色、深色与跟随系统三态切换。",
      "screens.capDevices":
        "设备机群管理：在线优先稳定排序、Web 远控与远程终端直达、批量运维与 WOL 唤醒。",
      "screens.capSetup":
        "客户端接入向导：一键生成配置串、跨平台静默装机脚本与离线高对比度 SVG 二维码。",
      "features.title": "单二进制覆盖自托管全部核心环节",
      "features.subtitle":
        "基于 Rust、Axum、SeaORM 2 与 React 19 从零独立编写，内嵌零外部依赖前端，替代分散的 hbbs、hbbr 与第三方后台组件。",
      "feat.1.title": "内置净室信令与零信任 ACL",
      "feat.1.desc":
        "原生接管 21115/21116 端口，支持 v0/v1 KeyExchange 加密握手、真源 IP 跨公网打洞、在线状态位图与三级权限 ACL，复用旧私钥即可零重配迁移。",
      "feat.2.title": "免客户端浏览器远控与远程终端",
      "feat.2.desc":
        "复用 21114 端口直连未修改官方桌面端，后端纯 Rust 零转码 E2EE 桥接；支持 WebCodecs GPU 与 Live WebM MSE 双轨解码、原生终端与限时访客链接。",
      "feat.3.title": "多 hbbr 中继池与内置中继",
      "feat.3.desc":
        "集中管理多台外部 hbbr 节点，支持 30 秒 RTT 探活、Split-Horizon CIDR 内外网分流与群组专属中继，或一键开启内置 21117 轻量中继与实时强踢。",
      "feat.4.title": "OIDC 单点登录、2FA 与静态加密",
      "feat.4.desc":
        "打通 Web 控制台与官方桌面/移动端 OIDC PKCE 登录，内置 RFC 6238 TOTP 2FA、一次性恢复码、最小权限 PAT 与 XSalsa20-Poly1305 静态信封加密。",
      "feat.5.title": "共享地址簿、群组角色与策略下发",
      "feat.5.desc":
        "兼容地址簿 v2/v1 与彩色标签共享，提供只读、控制与管理三级群组角色及会话水印，通过心跳增量下发 24 项客户端策略并支持 WOL 唤醒。",
      "feat.6.title": "实时事件推送、指标监控与批量装机",
      "feat.6.desc":
        "内置 SSE 实时推送、直连/中继链路诊断、Prometheus /metrics、6 渠道 Webhook、CSV 审计导出、JSON 备份恢复及跨平台静默装机脚本。",
      "arch.title": "三种部署形态，按需平滑演进",
      "arch.subtitle":
        "从 NAS 单容器全栈起步，按业务规模平滑扩展至跨地域多中继池，无需重新配置现有客户端。",
      "arch.tabBuiltin": "单容器内置全栈",
      "arch.tabEnterprise": "跨区多中继池",
      "arch.tabCompanion": "轻量控制伴侣",
      "arch.m1Title": "零外部依赖，一个容器即全栈",
      "arch.m1Desc":
        "适合 HomeLab、TrueNAS / 群晖 NAS 与中小团队。无需单独维护 hbbs 与 hbbr 容器，单个非 root 容器直接承载全部协议端口。",
      "arch.m1P1": "原生支持 1.4.x / 1.5.x+ KeyExchange 加密信令与真源 IP 跨公网打洞",
      "arch.m1P2": "将旧 hbbs 的 id_ed25519 放入 ./data 即可零重配接管现有客户端",
      "arch.m1P3": "搭配 Nginx Proxy Manager 或 Caddy 反代 21114 即可启用公网 HTTPS 与 WebGPU",
      "arch.m2Title": "跨区域多中继池与集中合规治理",
      "arch.m2Desc":
        "面向跨地域办公与大规模设备机群：由 RustDeck 负责零信任信令调度、PostgreSQL/MySQL 持久化与审计闭环，带宽转发分摊至多台边缘 hbbr 节点。",
      "arch.m2P1": "Split-Horizon CIDR 自动识别内网与公网来源，就近下发最优中继地址",
      "arch.m2P2": "设备群组绑定专属中继，配合 30 秒健康探测实现故障自动剔除",
      "arch.m2P3": "内置 migrate-data 命令行工具，可从 SQLite 无损迁移至 PostgreSQL 或 MySQL",
      "arch.m3Title": "无侵入叠加现有 hbbs / hbbr 基础设施",
      "arch.m3Desc":
        "如果已经稳定运行外部 hbbs / hbbr，或只想先补齐账号、地址簿与策略审计，仅开放 21114 端口即可运行控制平面。",
      "arch.m3P1": "保留原有信令与中继端口不动，客户端只需填写 API 服务器地址",
      "arch.m3P2": "可选开启透明 KeyExchange 代理，解决 1.4.x/1.5.x+ 登录连接开源 hbbs 报错",
      "arch.m3P3": "后续随时叠加 docker-compose.builtin.yml 即可平滑切入全栈模式",
      "compare.title": "与仅部署基础 hbbs / hbbr 的能力边界对比",
      "compare.subtitle":
        "客观对照只运行基础开源信令中继，与部署完整 RustDeck 控制平面的功能差异。",
      "compare.colCap": "能力维度",
      "compare.colBase": "仅部署开源 hbbs / hbbr",
      "compare.colRustdeck": "RustDeck（Apache-2.0 单二进制）",
      "compare.none": "不包含",
      "compare.r1Cap": "ID 注册、打洞与中继",
      "compare.r1Base": "原生支持（需分别维护 hbbs 与 hbbr）",
      "compare.r1Rd": "内置净室信令与中继 + 多 hbbr 节点池智能调度",
      "compare.r2Cap": "账号登录、2FA 与 SSO",
      "compare.r2Rd": "多用户、RFC 6238 TOTP 2FA、OIDC/OAuth2 SSO、PAT",
      "compare.r3Cap": "跨机地址簿与团队群组",
      "compare.r3Rd": "地址簿 v2/v1 共享、彩色标签、三级细粒度群组角色",
      "compare.r4Cap": "免客户端浏览器远控",
      "compare.r4Rd": "WebCodecs GPU / Live WebM MSE 双轨硬解 + 访客限时分享",
      "compare.r5Cap": "策略管控、审计与告警",
      "compare.r5Rd": "24 项策略下发、活跃会话强踢、6 渠道 Webhook、CSV 审计",
      "compare.r6Cap": "开源协议与合规性",
      "compare.r6Base": "AGPL-3.0",
      "compare.r6Rd": "Apache License 2.0（100% 净室独立实现）",
      "deploy.title": "1 分钟启动你的 RustDeck 服务器",
      "deploy.subtitle":
        "提供 amd64 / arm64 多架构 Docker 镜像与预编译单二进制，无硬编码默认管理员密码，首次启动通过一次性 Setup Token 初始化。",
      "deploy.tabAllInOne": "单容器全栈",
      "deploy.tabStandalone": "仅控制平面",
      "deploy.tabTruenas": "TrueNAS / 非 root",
      "deploy.tabBinary": "预编译单二进制",
      "deploy.setupTip":
        "部署完成后打开控制台「客户端接入」页面，即可一键生成多端静默装机脚本、配置串与离线 SVG 二维码。",
      "deploy.linkHttps": "HomeLab HTTPS 反代指南（含非 80/443 DNS-01）",
      "deploy.linkTemplates": "TrueNAS SCALE / Caddy / 1Panel 编排模板",
      "faq.title": "常见问题解答",
      "faq.q1": "从现有的开源 hbbs 迁移到 RustDeck 内置信令，客户端需要重新配置吗？",
      "faq.a1":
        "不需要。只需在启动前将旧 hbbs 的 id_ed25519 与 id_ed25519.pub 复制到 RustDeck 的 ./data/ 目录（或通过 RUSTDESK_RENDEZVOUS_KEY_FILE 指定路径），现有桌面端与移动端客户端无需修改 Key 或任何配置，即可直接切入并获得真源 IP 打洞与零信任 ACL。",
      "faq.q2": "内网只有 HTTP（未配置 HTTPS 证书）时，浏览器 Web 远控能正常使用吗？",
      "faq.a2":
        "可以。RustDeck 浏览器远控采用双轨硬件解码：在 HTTPS 或 localhost 下自动启用低延迟 WebCodecs GPU 硬解，在普通内网 HTTP 下会自动切换为纯前端 Live WebM MSE 解码通道。若希望开启 WebCodecs 与音频透传等完整能力，建议通过 Caddy 或 Nginx Proxy Manager 配置 HTTPS 反向代理。",
      "faq.q3": "官方客户端连接 RustDeck 的登录与地址簿协议安全吗？",
      "faq.a3":
        "RustDeck 默认无硬编码管理员密码，内置登录防爆破限流、UUID 防冒充校验、RFC 6238 TOTP 2FA、最小权限 PAT 与可选 MASTER_KEY 静态信封加密；Web 远控与原生信令全程执行端到端加密（NaCl XSalsa20-Poly1305）与 Ed25519 签名验证，公网部署时推荐配合 HTTPS 反代使用。",
      "faq.q4": "后续设备数量增长，可以从默认 SQLite 迁移到 PostgreSQL 或 MySQL 吗？",
      "faq.a4":
        "完全支持。内置 rustdeck migrate-data 命令行工具可将全部数据表无损从 SQLite 迁移至 PostgreSQL 或 MySQL/MariaDB，然后修改环境变量 RUSTDESK_DATABASE_URL 重启即可，所有账号、设备、策略、地址簿与审计历史完整保留。",
      "faq.q5": "RustDeck 与 RustDesk 官方团队是什么关系？",
      "faq.a5":
        "RustDeck 是以 Apache License 2.0 发布的独立第三方开源项目，与 RustDesk 官方团队及 Purslane Tech Pte. Ltd. 无隶属或赞助关系。所有服务端、内置信令/中继引擎、Web 远控引擎与前端界面均为 100% 净室独立编写，未复制或衍生自官方 AGPL-3.0 源代码。",
      "cta.title": "开始自托管你的私有远程桌面控制平面",
      "cta.subtitle":
        "Apache-2.0 开源、零订阅费、单二进制轻量运行，前往仓库获取源码与多架构镜像。",
      "cta.star": "前往 GitHub 查看源码",
      "footer.desc":
        "开源、轻量、单二进制的 RustDesk 全栈自托管控制平面、内置净室信令与中继服务器。",
      "footer.colDocs": "文档与资源",
      "footer.readmeZh": "中文完整文档 (README)",
      "footer.readmeEn": "English Documentation",
      "footer.httpsGuide": "HTTPS 反向代理实战指南",
      "footer.deployTemplates": "TrueNAS / Caddy / 1Panel 模板",
      "footer.releases": "版本发布与二进制下载",
      "footer.colCommunity": "社区与开源",
      "footer.issues": "问题反馈 (Issues)",
      "footer.disclaimer":
        "独立项目与商标免责声明：RustDeck 是以 Apache License 2.0 发布的独立第三方开源项目，与 RustDesk 官方团队及 Purslane Tech Pte. Ltd. 没有任何隶属、关联、赞助或背书关系。RustDesk 是 Purslane Tech Pte. Ltd. 的注册商标。本项目所有后端服务、信令/中继引擎、Web 远控引擎及前端界面均为净室独立编写。",
      "common.copy": "复制",
      "common.copied": "已复制",
      "toast.copied": "命令已复制到剪贴板",
      "toast.copyFail": "复制失败，请手动选中复制",
    },
    en: {
      "meta.title": "RustDeck · Single-Binary Open-Source RustDesk Control Plane",
      "meta.desc":
        "Apache-2.0 clean-room, single-binary RustDesk self-hosted control plane with built-in signaling, relay routing, browser GPU remote desktop, OIDC SSO, TOTP 2FA, and Address Book v2.",
      "nav.skip": "Skip to main content",
      "nav.features": "Features",
      "nav.architecture": "Architecture",
      "nav.compare": "Comparison",
      "nav.deploy": "Quick Start",
      "nav.faq": "FAQ",
      "nav.github": "Open GitHub Repository",
      "hero.title": "One binary for your RustDesk control plane",
      "hero.subtitle":
        "Built-in clean-room signaling, relay routing, browser GPU remote desktop, OIDC SSO, and TOTP 2FA for every official client.",
      "hero.ctaDeploy": "Deploy in one minute",
      "screens.tabDashDark": "Dashboard Dark",
      "screens.tabDashLight": "Dashboard Light",
      "screens.tabDevices": "Fleet Devices",
      "screens.tabSetup": "Client Setup",
      "screens.capDashDark":
        "Dark console overview: unified telemetry strip, live session disconnect controls, SSE sync status, and update checks.",
      "screens.capDashLight":
        "Light console overview: high-contrast architectural silver paper palette with Light, Dark, and System theme modes.",
      "screens.capDevices":
        "Fleet management: deterministic online-first sorting, browser Web Remote and Terminal shortcuts, batch ops, and WOL.",
      "screens.capSetup":
        "Client setup wizard: one-click config strings, silent Windows, macOS, and Linux provisioning scripts, and offline SVG QR codes.",
      "features.title": "Every core layer packaged in one binary",
      "features.subtitle":
        "Written from scratch in Rust with Axum, SeaORM 2, and React 19. An embedded zero-CDN console replaces separate hbbs, hbbr, and admin tools.",
      "feat.1.title": "Clean-room signaling and zero-trust ACL",
      "feat.1.desc":
        "Serves ports 21115 and 21116 directly with v0/v1 KeyExchange handshakes, true-IP NAT hole punching, online bitmaps, and 3-tier signaling ACLs. Reuse your existing hbbs key to migrate without touching clients.",
      "feat.2.title": "Clientless browser remote and terminal",
      "feat.2.desc":
        "Connects directly to unmodified desktop clients over port 21114 with zero-transcode Rust E2EE bridging, WebCodecs GPU or Live WebM MSE decoding, native browser terminal, and timed guest shares.",
      "feat.3.title": "Multi-hbbr relay pool and built-in relay",
      "feat.3.desc":
        "Manage external hbbr nodes with 30-second RTT probing, Split-Horizon CIDR routing, and per-group relay pinning, or enable the built-in port 21117 relay with live stream kick controls.",
      "feat.4.title": "OIDC single sign-on, 2FA, and at-rest encryption",
      "feat.4.desc":
        "Supports OIDC Discovery and PKCE S256 across both the web console and official desktop or mobile clients, alongside RFC 6238 TOTP 2FA, scoped PATs, and XSalsa20-Poly1305 envelope encryption.",
      "feat.5.title": "Shared address books, group roles, and 24 policies",
      "feat.5.desc":
        "Syncs Address Book v2 and v1 with color tags and shared permissions, enforces view, control, and manage group roles with session watermarks, and pushes 24 client policies over heartbeat.",
      "feat.6.title": "Live SSE push, metrics, and silent provisioning",
      "feat.6.desc":
        "Ships with live SSE updates, direct vs. relay route diagnostics, Prometheus /metrics, 6 webhook channels, UTF-8 BOM CSV audit exports, JSON backup/restore, and silent provisioning scripts.",
      "arch.title": "Three deployment topologies that grow with your fleet",
      "arch.subtitle":
        "Start from a single NAS container and expand to multi-region hbbr relay pools without reconfiguring clients.",
      "arch.tabBuiltin": "All-in-One Container",
      "arch.tabEnterprise": "Multi-Relay Pool",
      "arch.tabCompanion": "Companion Control Plane",
      "arch.m1Title": "Zero external dependencies in one container",
      "arch.m1Desc":
        "Built for HomeLabs, TrueNAS or Synology NAS, and small teams. A single non-root container handles API, signaling, and relay ports with embedded SQLite.",
      "arch.m1P1": "Native 1.4.x / 1.5.x+ KeyExchange encrypted signaling and true-IP hole punching",
      "arch.m1P2": "Drop your existing hbbs id_ed25519 key into ./data for zero-reconfiguration migration",
      "arch.m1P3": "Pair port 21114 with Nginx Proxy Manager or Caddy for HTTPS and WebGPU decoding",
      "arch.m2Title": "Multi-region relay pools with centralized governance",
      "arch.m2Desc":
        "Designed for distributed teams and larger fleets: RustDeck drives zero-trust signaling, PostgreSQL or MySQL storage, and auditing while offloading bandwidth to edge hbbr nodes.",
      "arch.m2P1": "Split-Horizon CIDR routes LAN and WAN peers to the closest relay node",
      "arch.m2P2": "Per-group relay pinning with 30-second health probes and automatic failover",
      "arch.m2P3": "Built-in migrate-data CLI moves losslessly from SQLite to PostgreSQL or MySQL",
      "arch.m3Title": "Non-invasive companion for existing hbbs and hbbr",
      "arch.m3Desc":
        "Already running external hbbs and hbbr? Expose port 21114 alone to add accounts, 2FA, OIDC SSO, address books, policies, and audits without touching existing relays.",
      "arch.m3P1": "Keep current ID and relay ports intact; point clients to the API URL only",
      "arch.m3P2": "Optional transparent KeyExchange proxy resolves 1.4.x / 1.5.x+ signed-in errors on open-source hbbs",
      "arch.m3P3": "Layer docker-compose.builtin.yml later whenever you are ready to switch to full-stack mode",
      "compare.title": "How RustDeck compares to standalone hbbs and hbbr",
      "compare.subtitle":
        "An objective breakdown of basic open-source signaling and relay versus running the full RustDeck control plane.",
      "compare.colCap": "Capability",
      "compare.colBase": "Standalone open-source hbbs / hbbr",
      "compare.colRustdeck": "RustDeck (Apache-2.0 single binary)",
      "compare.none": "Not included",
      "compare.r1Cap": "ID registry, hole punching, and relay",
      "compare.r1Base": "Included (requires separate hbbs and hbbr)",
      "compare.r1Rd": "Built-in clean-room signaling and relay plus multi-hbbr pool scheduling",
      "compare.r2Cap": "Accounts, 2FA, and SSO",
      "compare.r2Rd": "Multi-user auth, RFC 6238 TOTP 2FA, OIDC/OAuth2 SSO, scoped PATs",
      "compare.r3Cap": "Address books and team groups",
      "compare.r3Rd": "Address Book v2/v1 sharing, color tags, and 3-tier group permissions",
      "compare.r4Cap": "Clientless browser remote desktop",
      "compare.r4Rd": "WebCodecs GPU and Live WebM MSE decoding plus timed guest share links",
      "compare.r5Cap": "Policies, auditing, and alerts",
      "compare.r5Rd": "24 heartbeat policies, active session kick, 6 webhook channels, CSV export",
      "compare.r6Cap": "Open-source license",
      "compare.r6Base": "AGPL-3.0",
      "compare.r6Rd": "Apache License 2.0 (100% clean-room implementation)",
      "deploy.title": "Start your RustDeck server in one minute",
      "deploy.subtitle":
        "Multi-arch amd64/arm64 Docker images and prebuilt single binaries. No hardcoded admin password: first run prints a one-time Setup Token.",
      "deploy.tabAllInOne": "All-in-One Container",
      "deploy.tabStandalone": "Control Plane Only",
      "deploy.tabTruenas": "TrueNAS / Non-Root",
      "deploy.tabBinary": "Prebuilt Binary",
      "deploy.setupTip":
        "After startup, open the Client Setup page in the console to generate silent Windows, macOS, and Linux scripts, config strings, and offline SVG QR codes.",
      "deploy.linkHttps": "HomeLab HTTPS Reverse Proxy Guide (non-80/443 DNS-01)",
      "deploy.linkTemplates": "TrueNAS SCALE, Caddy, and 1Panel Compose Templates",
      "faq.title": "Frequently asked questions",
      "faq.q1": "Do existing clients need reconfiguration when migrating from open-source hbbs?",
      "faq.a1":
        "No. Copy your existing id_ed25519 and id_ed25519.pub files into ./data/ (or set RUSTDESK_RENDEZVOUS_KEY_FILE) before startup. Desktop and mobile clients keep their current key and immediately gain true-IP punching and zero-trust signaling ACLs.",
      "faq.q2": "Does Browser Web Remote work over plain LAN HTTP without HTTPS certificates?",
      "faq.a2":
        "Yes. RustDeck uses dual-track decoding: HTTPS and localhost automatically use low-latency WebCodecs GPU decoding, while plain HTTP falls back to a client-side Live WebM MSE pipeline. Put port 21114 behind Caddy or Nginx Proxy Manager for full WebCodecs and audio support.",
      "faq.q3": "How does RustDeck secure logins, credentials, and remote sessions?",
      "faq.a3":
        "There is no hardcoded admin password. RustDeck enforces login rate limiting, device UUID anti-spoofing, RFC 6238 TOTP 2FA, scoped PATs, and optional MASTER_KEY envelope encryption. Signaling and Web Remote preserve NaCl XSalsa20-Poly1305 E2EE and Ed25519 verification.",
      "faq.q4": "Can I start with SQLite and migrate to PostgreSQL or MySQL later?",
      "faq.a4":
        "Yes. Run the built-in rustdeck migrate-data command to copy every table losslessly from SQLite to PostgreSQL or MySQL/MariaDB, then point RUSTDESK_DATABASE_URL to the new database and restart.",
      "faq.q5": "Is RustDeck affiliated with the official RustDesk team?",
      "faq.a5":
        "No. RustDeck is an independent third-party open-source project released under Apache License 2.0, with no affiliation or endorsement from Purslane Tech Pte. Ltd. All backend services, signaling/relay engines, Web Remote bridging, and frontend code are clean-room implementations.",
      "cta.title": "Own your private remote desktop control plane",
      "cta.subtitle":
        "Apache-2.0 open source, zero subscription fees, and one lightweight binary. Explore the source code and multi-arch images on GitHub.",
      "cta.star": "View source on GitHub",
      "footer.desc":
        "Open-source, lightweight, single-binary RustDesk self-hosted control plane with clean-room signaling and relay.",
      "footer.colDocs": "Documentation",
      "footer.readmeZh": "Chinese Documentation (README)",
      "footer.readmeEn": "English Documentation",
      "footer.httpsGuide": "HTTPS Reverse Proxy Guide",
      "footer.deployTemplates": "TrueNAS / Caddy / 1Panel Templates",
      "footer.releases": "Releases & Prebuilt Binaries",
      "footer.colCommunity": "Community & License",
      "footer.issues": "Issue Tracker",
      "footer.disclaimer":
        "Independent project and trademark notice: RustDeck is an independent third-party open-source project licensed under Apache License 2.0 and is not affiliated with or endorsed by Purslane Tech Pte. Ltd. RustDesk is a registered trademark of Purslane Tech Pte. Ltd. All code in this repository is a clean-room implementation.",
      "common.copy": "Copy",
      "common.copied": "Copied",
      "toast.copied": "Command copied to clipboard",
      "toast.copyFail": "Copy failed, please select manually",
    },
  };

  let currentLang = document.documentElement.getAttribute("data-lang") || "zh-CN";
  if (!I18N[currentLang]) currentLang = "zh-CN";

  function t(key) {
    return (I18N[currentLang] && I18N[currentLang][key]) || key;
  }

  let toastTimer = null;
  function showToast(message) {
    const el = document.getElementById("toast");
    if (!el) return;
    el.textContent = message;
    el.classList.add("is-visible");
    window.clearTimeout(toastTimer);
    toastTimer = window.setTimeout(function () {
      el.classList.remove("is-visible");
    }, 2200);
  }

  function applyLanguage(lang, persist) {
    if (!I18N[lang]) return;
    currentLang = lang;
    document.documentElement.lang = lang;
    document.documentElement.setAttribute("data-lang", lang);
    document.title = t("meta.title");

    const descMeta = document.querySelector('meta[name="description"]');
    if (descMeta) descMeta.setAttribute("content", t("meta.desc"));

    document.querySelectorAll("[data-i18n]").forEach(function (node) {
      const key = node.getAttribute("data-i18n");
      if (key && I18N[lang][key] !== undefined) {
        node.textContent = I18N[lang][key];
      }
    });

    const langLabel = document.getElementById("lang-label");
    if (langLabel) langLabel.textContent = lang === "zh-CN" ? "EN" : "中文";

    const langBtn = document.getElementById("lang-toggle");
    if (langBtn) {
      langBtn.setAttribute(
        "aria-label",
        lang === "zh-CN" ? "Switch to English" : "切换为简体中文"
      );
    }

    if (persist) {
      try {
        localStorage.setItem(LANG_KEY, lang);
      } catch (e) {}
    }
  }

  function syncThemeIcons() {
    const isLight = document.documentElement.getAttribute("data-theme") === "light";
    const sun = document.getElementById("theme-icon-sun");
    const moon = document.getElementById("theme-icon-moon");
    const btn = document.getElementById("theme-toggle");
    if (sun) sun.hidden = isLight;
    if (moon) moon.hidden = !isLight;
    if (btn) {
      btn.setAttribute(
        "aria-label",
        isLight
          ? currentLang === "zh-CN"
            ? "切换为深色模式"
            : "Switch to dark mode"
          : currentLang === "zh-CN"
            ? "切换为浅色模式"
            : "Switch to light mode"
      );
    }
  }

  function initHeaderScroll() {
    const header = document.getElementById("site-header");
    if (!header) return;
    function update() {
      header.classList.toggle("is-scrolled", window.scrollY > 12);
    }
    update();
    window.addEventListener("scroll", update, { passive: true });
  }

  function initThemeToggle() {
    syncThemeIcons();
    const btn = document.getElementById("theme-toggle");
    if (!btn) return;
    btn.addEventListener("click", function () {
      const isLight = document.documentElement.getAttribute("data-theme") === "light";
      const next = isLight ? "dark" : "light";
      if (next === "light") {
        document.documentElement.setAttribute("data-theme", "light");
      } else {
        document.documentElement.removeAttribute("data-theme");
      }
      try {
        localStorage.setItem(THEME_KEY, next);
      } catch (e) {}
      syncThemeIcons();
    });
  }

  function initLanguageToggle() {
    applyLanguage(currentLang, false);
    const btn = document.getElementById("lang-toggle");
    if (!btn) return;
    btn.addEventListener("click", function () {
      applyLanguage(currentLang === "zh-CN" ? "en" : "zh-CN", true);
      syncThemeIcons();
    });
  }

  function initTabs() {
    const groups = document.querySelectorAll("[data-tabgroup]");
    groups.forEach(function (tablist) {
      const groupName = tablist.getAttribute("data-tabgroup");
      const tabs = Array.from(tablist.querySelectorAll('[role="tab"]'));

      function activateTab(tab, focusTab) {
        const key = tab.getAttribute("data-tab");
        tabs.forEach(function (item) {
          const active = item === tab;
          item.setAttribute("aria-selected", active ? "true" : "false");
          item.setAttribute("tabindex", active ? "0" : "-1");
          const panelId = item.getAttribute("aria-controls");
          const panel = panelId ? document.getElementById(panelId) : null;
          if (panel) panel.hidden = !active;
        });
        if (groupName === "screens" && key && STAGE_URLS[key]) {
          const urlEl = document.getElementById("stage-url");
          if (urlEl) urlEl.textContent = STAGE_URLS[key];
        }
        if (focusTab) tab.focus();
      }

      tabs.forEach(function (tab, index) {
        tab.addEventListener("click", function () {
          activateTab(tab, false);
        });
        tab.addEventListener("keydown", function (e) {
          if (e.key === "ArrowRight") {
            e.preventDefault();
            activateTab(tabs[(index + 1) % tabs.length], true);
          } else if (e.key === "ArrowLeft") {
            e.preventDefault();
            activateTab(tabs[(index - 1 + tabs.length) % tabs.length], true);
          } else if (e.key === "Home") {
            e.preventDefault();
            activateTab(tabs[0], true);
          } else if (e.key === "End") {
            e.preventDefault();
            activateTab(tabs[tabs.length - 1], true);
          }
        });
      });
    });
  }

  function copyText(text) {
    if (navigator.clipboard && window.isSecureContext) {
      return navigator.clipboard.writeText(text).then(
        function () {
          return true;
        },
        function () {
          return false;
        }
      );
    }
    try {
      const ta = document.createElement("textarea");
      ta.value = text;
      ta.setAttribute("readonly", "");
      ta.style.position = "fixed";
      ta.style.top = "-9999px";
      document.body.appendChild(ta);
      ta.select();
      const ok = document.execCommand("copy");
      document.body.removeChild(ta);
      return Promise.resolve(ok);
    } catch (e) {
      return Promise.resolve(false);
    }
  }

  function initCopyButtons() {
    const buttons = document.querySelectorAll("[data-copy-target]");
    buttons.forEach(function (btn) {
      btn.addEventListener("click", function () {
        const targetId = btn.getAttribute("data-copy-target");
        const codeEl = targetId ? document.getElementById(targetId) : null;
        if (!codeEl) return;
        const label = btn.querySelector("span");
        copyText(codeEl.textContent || "").then(function (ok) {
          if (!ok) {
            showToast(t("toast.copyFail"));
            return;
          }
          btn.classList.add("is-copied");
          if (label) label.textContent = t("common.copied");
          showToast(t("toast.copied"));
          window.setTimeout(function () {
            btn.classList.remove("is-copied");
            if (label) label.textContent = t("common.copy");
          }, 1800);
        });
      });
    });
  }

  function initMobileMenu() {
    const btn = document.getElementById("mobile-menu-btn");
    const drawer = document.getElementById("mobile-drawer");
    if (!btn || !drawer) return;

    function setOpen(open) {
      drawer.classList.toggle("is-open", open);
      drawer.setAttribute("aria-hidden", open ? "false" : "true");
      btn.setAttribute("aria-expanded", open ? "true" : "false");
      document.body.style.overflow = open ? "hidden" : "";
    }

    btn.addEventListener("click", function () {
      setOpen(!drawer.classList.contains("is-open"));
    });

    drawer.addEventListener("click", function (e) {
      if (e.target === drawer || e.target.closest("a")) {
        setOpen(false);
      }
    });

    document.addEventListener("keydown", function (e) {
      if (e.key === "Escape" && drawer.classList.contains("is-open")) {
        setOpen(false);
        btn.focus();
      }
    });
  }

  function applyGitHubMeta(meta) {
    if (!meta) return;
    if (meta.tag && typeof meta.tag === "string") {
      document.querySelectorAll("[data-release-tag]").forEach(function (el) {
        el.textContent = meta.tag;
      });
    }
    if (typeof meta.stars === "number" && meta.stars > 0) {
      const formatted =
        meta.stars >= 1000 ? (meta.stars / 1000).toFixed(1) + "k" : String(meta.stars);
      document.querySelectorAll("[data-star-count]").forEach(function (el) {
        el.textContent = formatted;
        el.hidden = false;
      });
    }
  }

  function hydrateGitHubMeta() {
    try {
      const cachedRaw = sessionStorage.getItem(GH_CACHE_KEY);
      if (cachedRaw) {
        const cached = JSON.parse(cachedRaw);
        if (cached && Date.now() - cached.ts < GH_CACHE_TTL_MS) {
          applyGitHubMeta(cached);
          return;
        }
      }
    } catch (e) {}

    Promise.allSettled([
      fetch("https://api.github.com/repos/DarrenLuo/rustdeck", {
        headers: { Accept: "application/vnd.github+json" },
      }).then(function (r) {
        return r.ok ? r.json() : null;
      }),
      fetch("https://api.github.com/repos/DarrenLuo/rustdeck/releases/latest", {
        headers: { Accept: "application/vnd.github+json" },
      }).then(function (r) {
        return r.ok ? r.json() : null;
      }),
    ]).then(function (results) {
      const repo = results[0].status === "fulfilled" ? results[0].value : null;
      const rel = results[1].status === "fulfilled" ? results[1].value : null;
      const meta = {
        stars: repo && typeof repo.stargazers_count === "number" ? repo.stargazers_count : 0,
        tag: rel && typeof rel.tag_name === "string" ? rel.tag_name : "",
        ts: Date.now(),
      };
      applyGitHubMeta(meta);
      try {
        sessionStorage.setItem(GH_CACHE_KEY, JSON.stringify(meta));
      } catch (e) {}
    });
  }

  initHeaderScroll();
  initLanguageToggle();
  initThemeToggle();
  initTabs();
  initCopyButtons();
  initMobileMenu();
  hydrateGitHubMeta();
})();
