/* ==========================================================================
   RustDeck GitHub Pages — Bilingual i18n, Theme, Accessible Tabs & Live Meta
   ========================================================================== */

(function () {
  "use strict";

  const THEME_KEY = "rustdeck_pages_theme";
  const LANG_KEY = "rustdeck_pages_lang";
  const GH_CACHE_KEY = "rustdeck_pages_gh_meta_v1";
  const GH_CACHE_TTL_MS = 10 * 60 * 1000;

  const SHOWCASE_URLS = {
    fleet: "https://rustdeck.example.com/devices",
    remote: "https://rustdeck.example.com/remote/342300105",
    signaling: "https://rustdeck.example.com/system#signaling-relay",
  };

  const I18N = {
    "zh-CN": {
      "meta.title": "RustDeck — 开源单二进制 RustDesk 全栈自托管控制平面与内置信令/中继",
      "meta.desc":
        "RustDeck 是 Apache-2.0 开源、轻量、单二进制的 RustDesk 自托管控制平面、内置净室信令与中继服务器，集成免客户端 Web 远程控制、OIDC SSO、TOTP 2FA、地址簿与多数据库支持。",
      "nav.skip": "跳至正文内容",
      "nav.features": "核心特性",
      "nav.screenshots": "界面实景",
      "nav.architecture": "系统架构",
      "nav.compare": "能力对比",
      "nav.deploy": "快速部署",
      "nav.faq": "常见问题",
      "nav.github": "访问 GitHub 仓库",
      "hero.eyebrowClean": "100% 净室独立实现",
      "hero.titleStart": "单二进制搞定",
      "hero.titleAccent": "RustDesk 全栈自托管",
      "hero.subtitle":
        "开源、轻量的 Rust 控制平面、内置净室信令与中继引擎。开箱集成零依赖现代 Web 控制台、免客户端浏览器 GPU 远控、OIDC SSO、TOTP 2FA 与地址簿同步，原生兼容全平台官方客户端。",
      "hero.ctaDeploy": "一分钟 Docker 部署",
      "hero.ctaGithub": "查看源码与文档",
      "hero.ctaReleases": "下载预编译版本",
      "metrics.allInOne": "单二进制覆盖 API / 信令 / 中继",
      "metrics.webRemote": "每路 Web 远控零转码内存开销",
      "metrics.databases": "SeaORM 异步多数据库无缝迁移",
      "metrics.embedded": "前端编译期内嵌，离线内网秒开",
      "showcase.tabFleet": "设备机群控制台",
      "showcase.tabRemote": "浏览器 Web 远控",
      "showcase.tabSignaling": "内置信令与中继池",
      "mock.navOverview": "总览仪表盘",
      "mock.navDevices": "设备管理",
      "mock.navAb": "地址簿",
      "mock.navSecurity": "安全与 2FA",
      "mock.navSystem": "系统与集成",
      "mock.kpiOnline": "在线设备",
      "mock.kpiActive": "活跃远控会话",
      "mock.kpiAcl": "信令零信任 ACL",
      "mock.kpiDb": "存储引擎",
      "mock.thHost": "主机名（在线优先 · A–Z 稳定排序）",
      "mock.thId": "RustDesk ID",
      "mock.thOs": "系统与组",
      "mock.thSession": "当前会话 / 链路",
      "mock.lanDirect": "局域网直连 · WebGPU",
      "mock.relayPool": "中继池 · 14 ms",
      "mock.viewOnly": "只读访客分享中",
      "mock.offlineWol": "离线 · 支持一键 WOL 唤醒",
      "mock.zeroTranscode": "零转码桥接",
      "mock.fileStream": "流式文件传输（零落盘）",
      "mock.privacyScreen": "远端隐私屏",
      "mock.touchpad": "触控板 & 双指缩放",
      "mock.guestShare": "限时访客分享",
      "mock.builtinPorts": "单容器内置端口矩阵",
      "mock.port21114": "Axum API · Web 控制台 · Web 远控",
      "mock.port21115": "NAT 探测 · 客户端在线绿点位图",
      "mock.port21116": "v0/v1 KeyExchange · 真源 IP 打洞 · ACL",
      "mock.port21117": "内置轻量中继 · 流量指标 · 实时强踢",
      "mock.relayPoolTitle": "多 hbbr 中继节点池 & Split-Horizon 路由",
      "features.kicker": "Core Capabilities",
      "features.title": "从个人极客到企业机群的全栈能力",
      "features.subtitle":
        "基于 Rust + Axum + SeaORM 2 与 React 19 从零独立构建，单二进制直接替代传统分散组件，不依赖任何闭源模块。",
      "feat.1.title": "内置净室信令引擎 & 零信任 ACL",
      "feat.1.desc":
        "单二进制完整接管 21115/21116，原生支持 v0/v1 KeyExchange 加密握手、真源 IP 跨公网 TCP/UDP 打洞、WebRTC ICE 与在线绿点；支持三级零信任 ACL，并对官方桌面端下发服务端强制只读掩码。复用旧 hbbs 私钥即可零重配迁移。",
      "feat.2.title": "免客户端浏览器远控 & 原生远程终端",
      "feat.2.desc":
        "复用 21114 端口直连官方未修改桌面端，后端纯 Rust 零转码 E2EE 桥接；双轨硬解（WebCodecs GPU / Live WebM MSE），内置原生浏览器远程终端（/terminal/:id）、画布拖拽上传、双向 PNG 图像剪贴板、Opus 音频、隐私屏与限时访客分享。",
      "feat.3.title": "多 hbbr 中继池 & 内置中继",
      "feat.3.desc":
        "控制台集中管理多台外部 hbbr 节点，支持 30 秒后台 RTT 探活、Split-Horizon CIDR 内外网分流与群组专属中继绑定；同时内置可选的 21117 净室轻量中继，支持流量监控与一键强踢活跃流。",
      "feat.4.title": "OIDC SSO、TOTP 2FA 与静态加密",
      "feat.4.desc":
        "支持 OIDC Discovery 与 OAuth2（PKCE S256），同时打通 Web 控制台与官方原生客户端单点登录；内置 RFC 6238 TOTP 2FA、8 组恢复码、最小权限 PAT 令牌以及基于 MASTER_KEY 的 XSalsa20-Poly1305 静态信封加密。",
      "feat.5.title": "地址簿、群组角色与 24 项策略",
      "feat.5.desc":
        "完整兼容地址簿 v2/v1、彩色标签与共享权限；支持 view_only / control / manage 细粒度群组角色与动态防泄密水印；内置 24 项客户端策略模板心跳增量下发、批量运维、设备在线率时间线与纯 Rust WOL 唤醒。",
      "feat.6.title": "SSE 实时推送、链路诊断与一键部署",
      "feat.6.desc":
        "内置 SSE 实时事件流、直连/中继原因透视诊断、Prometheus /metrics、6 渠道 Webhook、UTF-8 BOM CSV 审计导出、JSON 备份恢复、可选版本更新检测，以及 Windows/macOS/Linux 静默批量部署脚本与手机扫码向导。",
      "screens.kicker": "Live Interface",
      "screens.title": "真实运行界面截图（深 / 浅双主题）",
      "screens.subtitle":
        "以下全部界面截取自真实运行的 RustDeck v1.0.0 单二进制嵌入式 Web 控制台，无任何外部 CDN 依赖。",
      "screens.tabDashDark": "总览仪表盘（深色）",
      "screens.tabDashLight": "总览仪表盘（浅色）",
      "screens.tabDevices": "设备机群管理",
      "screens.tabSetup": "客户端接入 & 扫码",
      "screens.capDashDark": "总览仪表盘深色主题：实时 SSE 连接状态、链路诊断标签、运行版本徽章与更新检测。",
      "screens.capDashLight": "总览仪表盘浅色主题：无闪烁三态主题切换（浅色 / 深色 / 跟随系统），支持中英文一键切换。",
      "screens.capDevices": "设备机群管理：在线优先 A–Z 确定性稳定排序、Web 远控与浏览器远程终端入口、批量运维与 WOL 一键唤醒。",
      "screens.capSetup": "客户端接入向导：一键生成配置串、Windows/macOS/Linux 静默部署脚本，以及离线高对比度 SVG 二维码。",
      "arch.kicker": "Flexible Topology",
      "arch.title": "三种部署形态，按需平滑演进",
      "arch.subtitle": "从一台 NAS 的单容器全栈，到跨地域高并发多中继池，无需重构客户端即可随时切换。",
      "arch.tabBuiltin": "① 单容器内置全栈（推荐）",
      "arch.tabEnterprise": "② 企业高并发多中继池",
      "arch.tabCompanion": "③ 轻量控制平面伴侣",
      "arch.m1Title": "零外部依赖，一个容器即全栈",
      "arch.m1Desc":
        "最适合 HomeLab、TrueNAS / 群晖 NAS 与中小团队。无需再维护独立的 hbbs 与 hbbr 容器，单个非 root 容器直接覆盖全部协议端口。",
      "arch.m1P1": "原生支持 1.4.x / 1.5.x+ KeyExchange 加密信令与真源 IP 跨公网打洞",
      "arch.m1P2": "拷贝旧 hbbs 的 id_ed25519 到 ./data 即可零重配无缝接管现有客户端",
      "arch.m1P3": "搭配 Nginx / Caddy 反代 21114 即可开启公网 HTTPS 与 WebGPU 加速",
      "arch.m2Title": "跨区域多中继池 + 集中合规治理",
      "arch.m2Desc":
        "面向跨地域办公与大规模设备机群：由 RustDeck 负责零信任信令调度、PostgreSQL/MySQL 持久化与 SSO/审计闭环，大带宽转发弹性分摊给多台边缘 hbbr 节点。",
      "arch.m2P1": "Split-Horizon CIDR 自动识别内网/公网来源，就近下发最优中继地址",
      "arch.m2P2": "设备群组绑定专属中继 + 30 秒健康探测故障自动剔除与粘性路由",
      "arch.m2P3": "内置 migrate-data CLI 可从 SQLite 一键无损迁移至 PostgreSQL / MySQL",
      "arch.m3Title": "无侵入叠加现有 hbbs / hbbr 基础设施",
      "arch.m3Desc":
        "如果你已经稳定运行着外部 hbbs / hbbr，或仅想先补齐账号体系、地址簿同步与策略审计，只需仅开放 21114 端口运行控制平面即可。",
      "arch.m3P1": "零改动原有信令与中继端口，客户端仅新增填写 API 服务器地址",
      "arch.m3P2": "可选开启透明 KeyExchange 代理，彻底修复 1.4.x/1.5.x+ 登录连接开源 hbbs 报错",
      "arch.m3P3": "未来随时通过叠加 docker-compose.builtin.yml 平滑升级至全栈模式",
      "compare.kicker": "Why RustDeck",
      "compare.title": "为什么在开源自托管方案中选择 RustDeck？",
      "compare.subtitle": "客观对比仅部署基础信令/中继（hbbs/hbbr）与部署全栈 RustDeck 控制平面的能力边界。",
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
      "deploy.kicker": "Quick Start",
      "deploy.title": "1 分钟启动你的 RustDeck 服务器",
      "deploy.subtitle":
        "提供多架构 Docker 镜像（amd64 / arm64）与单二进制预编译包，无硬编码默认管理员密码，首次启动通过一次性 Setup Token 安全初始化。",
      "deploy.tabAllInOne": "单容器全栈（推荐）",
      "deploy.tabStandalone": "仅控制平面",
      "deploy.tabTruenas": "TrueNAS / 非 root",
      "deploy.tabBinary": "预编译单二进制",
      "deploy.setupTip":
        "部署完成后打开 Web 控制台「客户端接入」页面，可一键生成 Windows / macOS / Linux 静默批量部署脚本与配置串，以及供 Android / iOS 手机端直接扫码导入的高对比度 SVG 二维码。",
      "deploy.linkHttps": "HomeLab HTTPS 反代实战指南（含非 80/443 DNS-01）",
      "deploy.linkTemplates": "TrueNAS SCALE / Caddy / 1Panel 编排模板",
      "faq.title": "常见问题解答",
      "faq.q1": "从现有的开源 hbbs 迁移到 RustDeck 内置信令，客户端需要重新配置吗？",
      "faq.a1":
        "不需要。只需在启动前将旧 hbbs 的 id_ed25519 与 id_ed25519.pub 复制到 RustDeck 的 ./data/ 目录（或通过 RUSTDESK_RENDEZVOUS_KEY_FILE 指定路径），现有桌面端与移动端客户端无需修改 Key 或任何配置，即可无缝切入并立享真源 IP 打洞与零信任信令 ACL。",
      "faq.q2": "内网只有 HTTP（没有配置 HTTPS 证书）时，浏览器 Web 远控能正常使用吗？",
      "faq.a2":
        "可以。RustDeck 浏览器远控采用双轨硬件解码：在 HTTPS 或 localhost 下自动启用超低延迟 WebCodecs GPU 硬解；在普通内网 HTTP 下会自动切换为纯前端 Live WebM MSE 硬解通道。若希望开启 WebCodecs 与音频透传等完整能力，建议通过 Caddy 或 Nginx Proxy Manager 配置 HTTPS 反向代理。",
      "faq.q3": "官方客户端连接 RustDeck 的登录与地址簿协议安全吗？",
      "faq.a3":
        "RustDeck 默认无硬编码管理员密码，内置登录防爆破限流、UUID 防冒充校验、RFC 6238 TOTP 2FA、最小权限 PAT 与可选 MASTER_KEY 静态信封加密；Web 远控与原生信令全程执行端到端加密（NaCl XSalsa20-Poly1305）与 Ed25519 签名验证，公网部署时推荐配合 HTTPS 反代使用。",
      "faq.q4": "后续设备数量增长，可以从默认 SQLite 迁移到 PostgreSQL 或 MySQL 吗？",
      "faq.a4":
        "完全支持。内置 rustdeck migrate-data 命令行工具可将全部数据表无损从 SQLite 迁移至 PostgreSQL 或 MySQL/MariaDB，然后修改环境变量 RUSTDESK_DATABASE_URL 重启即可，所有账号、设备、策略、地址簿与审计历史完整保留。",
      "faq.q5": "RustDeck 与 RustDesk 官方团队是什么关系？",
      "faq.a5":
        "RustDeck 是以 Apache License 2.0 发布的独立第三方开源项目，与 RustDesk 官方团队及 Purslane Tech Pte. Ltd. 无隶属或赞助关系。所有服务端、内置信令/中继引擎、Web 远控引擎与前端界面均为 100% 净室独立编写，未复制或衍生自官方 AGPL-3.0 源代码。",
      "cta.title": "准备好掌控你的私有远程桌面基础设施了吗？",
      "cta.subtitle": "完全开源、零订阅费、单二进制轻量运行。欢迎在 GitHub 点亮 Star、提交 Issue 或参与贡献。",
      "cta.star": "前往 GitHub 点亮 Star",
      "cta.docs": "阅读完整文档",
      "footer.desc": "开源、轻量、单二进制的 RustDesk 全栈自托管控制平面、内置净室信令与中继服务器。",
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
      "meta.title": "RustDeck — Open-Source Single-Binary RustDesk Control Plane & Built-In Signaling/Relay",
      "meta.desc":
        "Apache-2.0 clean-room, single-binary RustDesk self-hosted control plane with built-in signaling/relay, browser GPU Web Remote, OIDC SSO, TOTP 2FA, Address Book v2 & SQLite/PostgreSQL/MySQL.",
      "nav.skip": "Skip to main content",
      "nav.features": "Features",
      "nav.screenshots": "Screenshots",
      "nav.architecture": "Architecture",
      "nav.compare": "Comparison",
      "nav.deploy": "Quick Start",
      "nav.faq": "FAQ",
      "nav.github": "Open GitHub Repository",
      "hero.eyebrowClean": "100% Clean-Room Implementation",
      "hero.titleStart": "Single-Binary",
      "hero.titleAccent": "RustDesk Full-Stack Control Plane",
      "hero.subtitle":
        "Lightweight Rust API server, built-in clean-room signaling & relay engine, embedded zero-CDN Web Console, browser GPU Web Remote, OIDC SSO, TOTP 2FA, and Address Book sync — natively compatible with official clients.",
      "hero.ctaDeploy": "Deploy in 1 Minute",
      "hero.ctaGithub": "View Source & Docs",
      "hero.ctaReleases": "Download Releases",
      "metrics.allInOne": "One binary covers API, Signaling & Relay",
      "metrics.webRemote": "Zero-transcode RAM per Web Remote session",
      "metrics.databases": "Async SeaORM multi-database with CLI migration",
      "metrics.embedded": "Compile-time embedded SPA for air-gapped LANs",
      "showcase.tabFleet": "Fleet Web Console",
      "showcase.tabRemote": "Browser Web Remote",
      "showcase.tabSignaling": "Signaling & Relay Pool",
      "mock.navOverview": "Dashboard",
      "mock.navDevices": "Devices",
      "mock.navAb": "Address Books",
      "mock.navSecurity": "Security & 2FA",
      "mock.navSystem": "System & Ops",
      "mock.kpiOnline": "Online Devices",
      "mock.kpiActive": "Live Remote Sessions",
      "mock.kpiAcl": "Signaling ACL",
      "mock.kpiDb": "Storage Engine",
      "mock.thHost": "Hostname (Online First · Stable A–Z)",
      "mock.thId": "RustDesk ID",
      "mock.thOs": "Platform & Group",
      "mock.thSession": "Active Route / Status",
      "mock.lanDirect": "LAN Direct · WebGPU",
      "mock.relayPool": "Relay Pool · 14 ms",
      "mock.viewOnly": "Read-Only Guest Share",
      "mock.offlineWol": "Offline · One-Click WOL",
      "mock.zeroTranscode": "Zero-Transcode Bridge",
      "mock.fileStream": "Streaming File Transfer (Zero Disk)",
      "mock.privacyScreen": "Privacy Screen",
      "mock.touchpad": "Touchpad & Pinch Zoom",
      "mock.guestShare": "Timed Guest Share",
      "mock.builtinPorts": "Single-Container Port Matrix",
      "mock.port21114": "Axum API · Web Console · Web Remote",
      "mock.port21115": "NAT Probe · Online Green-Dot Bitmap",
      "mock.port21116": "v0/v1 KeyExchange · True-IP Punch · ACL",
      "mock.port21117": "Built-In Relay · Metrics · Live Stream Kick",
      "mock.relayPoolTitle": "Multi-hbbr Relay Pool & Split-Horizon Routing",
      "features.kicker": "Core Capabilities",
      "features.title": "Full-Stack Governance from HomeLab to Enterprise",
      "features.subtitle":
        "Engineered from scratch with Rust + Axum + SeaORM 2 and React 19. One lightweight binary replaces scattered services with zero proprietary lock-in.",
      "feat.1.title": "Built-In Clean-Room Signaling & Zero-Trust ACL",
      "feat.1.desc":
        "Natively serves 21115/21116 with v0/v1 KeyExchange handshakes, true-source-IP TCP/UDP hole punching, WebRTC ICE, and online green-dot bitmaps. Enforces 3-tier signaling ACLs and injects server-authoritative read-only masks into unmodified desktop clients.",
      "feat.2.title": "Clientless Web Remote & Native Browser Terminal",
      "feat.2.desc":
        "Connect straight to unmodified desktop clients over port 21114 with zero-transcode Rust E2EE bridging. Dual-track decoding (WebCodecs GPU / Live WebM MSE), native browser Remote Terminal (/terminal/:id), drag-drop file upload, PNG image clipboard, Opus audio & timed guest shares.",
      "feat.3.title": "Multi-hbbr Relay Pool & Built-In Relay",
      "feat.3.desc":
        "Manage multiple external hbbr nodes from the console with 30s TCP RTT probing, Split-Horizon CIDR routing, and per-group relay pinning — or toggle the optional built-in :21117 clean-room relay for single-container deployment with live stream kick.",
      "feat.4.title": "OIDC SSO, TOTP 2FA & At-Rest Encryption",
      "feat.4.desc":
        "Zero-restart OIDC Discovery & OAuth2 (PKCE S256) working across both the Web Console and official native desktop/mobile clients. Includes RFC 6238 TOTP 2FA with 8 recovery codes, scoped PATs, and MASTER_KEY XSalsa20-Poly1305 envelope encryption.",
      "feat.5.title": "Address Books, Group Roles & 24 Policies",
      "feat.5.desc":
        "Full Address Book v2/v1 sync with ARGB tags and shared permissions; fine-grained view_only / control / manage group roles with tamper-resistant session watermarks; 24 heartbeat-pushed client policies, batch fleet ops, uptime timelines & Wake-on-LAN.",
      "feat.6.title": "SSE Live Push, Route Diagnostics & Fleet Scripts",
      "feat.6.desc":
        "Real-time SSE event streaming, direct vs. relay route diagnostics, Prometheus /metrics, 6-channel Webhooks, UTF-8 BOM CSV exports, JSON backup/restore, optional update checks, plus Windows/macOS/Linux silent provisioning scripts & mobile QR wizard.",
      "screens.kicker": "Live Interface",
      "screens.title": "Authentic Console Screenshots (Dark & Light)",
      "screens.subtitle":
        "Captured directly from a live RustDeck v1.0.0 single-binary embedded Web Console with zero external CDN dependencies.",
      "screens.tabDashDark": "Dashboard (Dark)",
      "screens.tabDashLight": "Dashboard (Light)",
      "screens.tabDevices": "Fleet Devices",
      "screens.tabSetup": "Client Setup & QR",
      "screens.capDashDark": "Dashboard in dark mode: real-time SSE status, route diagnostics pills, running version badge & update checker.",
      "screens.capDashLight": "Dashboard in light mode: zero-flash three-state theme (Light / Dark / System) and instant zh-CN / English switching.",
      "screens.capDevices": "Fleet Devices: deterministic online-first A–Z sorting, Web Remote & Browser Terminal actions, batch ops & one-click WOL.",
      "screens.capSetup": "Client Setup wizard: one-click config strings, silent Windows/macOS/Linux provisioning scripts & offline SVG QR code.",
      "arch.kicker": "Flexible Topology",
      "arch.title": "Three Deployment Topologies, Seamless Growth",
      "arch.subtitle":
        "Start with a single NAS container and scale out to global multi-hbbr relay pools without reconfiguring clients.",
      "arch.tabBuiltin": "1. All-in-One Container (Recommended)",
      "arch.tabEnterprise": "2. Enterprise Multi-Relay Pool",
      "arch.tabCompanion": "3. Companion Control Plane",
      "arch.m1Title": "Zero External Dependencies — One Container Full Stack",
      "arch.m1Desc":
        "Ideal for HomeLabs, TrueNAS / Synology NAS, and small-to-medium teams. No separate hbbs or hbbr containers required — a single non-root container handles every port.",
      "arch.m1P1": "Native 1.4.x / 1.5.x+ KeyExchange encrypted signaling & true-source-IP hole punching",
      "arch.m1P2": "Drop your existing hbbs id_ed25519 key into ./data for zero-reconfiguration migration",
      "arch.m1P3": "Pair port 21114 with Caddy or Nginx Proxy Manager for HTTPS & WebGPU acceleration",
      "arch.m2Title": "Multi-Region Relay Pool + Centralized Governance",
      "arch.m2Desc":
        "Built for distributed teams and large fleets: RustDeck drives zero-trust signaling, PostgreSQL/MySQL persistence, and SSO/auditing while offloading bandwidth to edge hbbr nodes.",
      "arch.m2P1": "Split-Horizon CIDR automatically routes LAN vs WAN peers to the nearest relay",
      "arch.m2P2": "Per-group relay pinning with 30s health probes, automatic failover & sticky selection",
      "arch.m2P3": "Built-in migrate-data CLI migrates losslessly from SQLite to PostgreSQL or MySQL",
      "arch.m3Title": "Non-Invasive Companion for Existing hbbs / hbbr",
      "arch.m3Desc":
        "Already running external hbbs/hbbr? Expose only port 21114 to add accounts, 2FA/SSO, address books, policies, and audit trails with zero disruption.",
      "arch.m3P1": "Keep existing ID & relay ports untouched; simply point clients to the API URL",
      "arch.m3P2": "Optional transparent KeyExchange proxy fixes 1.4.x/1.5.x+ signed-in errors against open-source hbbs",
      "arch.m3P3": "Upgrade anytime by layering docker-compose.builtin.yml with zero client changes",
      "compare.kicker": "Why RustDeck",
      "compare.title": "How RustDeck Elevates Open-Source Self-Hosting",
      "compare.subtitle":
        "An objective look at running standalone hbbs/hbbr versus adding or migrating to the RustDeck full-stack control plane.",
      "compare.colCap": "Capability",
      "compare.colBase": "Open-Source hbbs / hbbr Only",
      "compare.colRustdeck": "RustDeck (Apache-2.0 Single Binary)",
      "compare.none": "Not included",
      "compare.r1Cap": "ID Signaling, Punching & Relay",
      "compare.r1Base": "Included (separate hbbs & hbbr services)",
      "compare.r1Rd": "Built-in clean-room signaling & relay + multi-hbbr smart routing",
      "compare.r2Cap": "User Accounts, 2FA & SSO",
      "compare.r2Rd": "Multi-user RBAC, RFC 6238 TOTP 2FA, OIDC/OAuth2 SSO, Scoped PATs",
      "compare.r3Cap": "Address Books & Team Groups",
      "compare.r3Rd": "Address Book v2/v1 sync, ARGB tags & fine-grained group roles",
      "compare.r4Cap": "Clientless Browser Web Remote",
      "compare.r4Rd": "Dual-track WebCodecs GPU / Live WebM MSE + timed guest share links",
      "compare.r5Cap": "Policies, Audits & Alerting",
      "compare.r5Rd": "24 heartbeat policies, live kick, 6 Webhook channels & CSV exports",
      "compare.r6Cap": "License & Clean-Room Status",
      "compare.r6Base": "AGPL-3.0",
      "compare.r6Rd": "Apache License 2.0 (100% clean-room implementation)",
      "deploy.kicker": "Quick Start",
      "deploy.title": "Launch Your RustDeck Server in 1 Minute",
      "deploy.subtitle":
        "Multi-arch Docker images (amd64 / arm64) and prebuilt single binaries. No hardcoded admin passwords — first run bootstraps safely via a single-use Setup Token.",
      "deploy.tabAllInOne": "All-in-One Docker (Recommended)",
      "deploy.tabStandalone": "Control Plane Only",
      "deploy.tabTruenas": "TrueNAS / Non-Root",
      "deploy.tabBinary": "Prebuilt Single Binary",
      "deploy.setupTip":
        "Once running, open the built-in Client Setup wizard in the Web Console to generate silent Windows/macOS/Linux fleet provisioning scripts, config strings, and offline SVG QR codes for Android/iOS.",
      "deploy.linkHttps": "HomeLab HTTPS Reverse Proxy Guide (incl. Non-443 DNS-01)",
      "deploy.linkTemplates": "TrueNAS SCALE / Caddy / 1Panel Compose Templates",
      "faq.title": "Frequently Asked Questions",
      "faq.q1": "Do I need to reconfigure clients when migrating from an existing hbbs server?",
      "faq.a1":
        "No. Copy your existing hbbs id_ed25519 and id_ed25519.pub files into ./data/ (or point RUSTDESK_RENDEZVOUS_KEY_FILE to them) before starting RustDeck. Every existing desktop and mobile client continues working with zero key changes while immediately gaining true-source-IP punching and signaling ACLs.",
      "faq.q2": "Does Browser Web Remote work on a plain HTTP LAN without HTTPS certificates?",
      "faq.a2":
        "Yes. RustDeck uses dual-track hardware decoding: HTTPS and localhost use ultra-low-latency WebCodecs GPU decoding, while plain HTTP LAN sessions automatically switch to pure-frontend Live WebM MSE hardware decoding. Placing Caddy or Nginx Proxy Manager in front for HTTPS unlocks full WebCodecs and Opus audio.",
      "faq.q3": "How does RustDeck secure accounts, secrets, and remote sessions?",
      "faq.a3":
        "RustDeck ships with zero default passwords, brute-force rate limiting, UUID anti-spoofing, RFC 6238 TOTP 2FA, least-privilege PATs, and optional MASTER_KEY envelope encryption at rest. Native signaling and Web Remote enforce end-to-end NaCl encryption and Ed25519 signature verification.",
      "faq.q4": "Can I start on SQLite and migrate to PostgreSQL or MySQL later?",
      "faq.a4":
        "Yes. Use the built-in rustdeck migrate-data CLI command to copy all tables losslessly from SQLite to PostgreSQL or MySQL/MariaDB, then update RUSTDESK_DATABASE_URL and restart. All users, devices, policies, address books, and audits stay intact.",
      "faq.q5": "Is RustDeck affiliated with the official RustDesk team?",
      "faq.a5":
        "No. RustDeck is an independent third-party open-source project licensed under Apache-2.0 and is not affiliated with, sponsored by, or endorsed by Purslane Tech Pte. Ltd. All backend, signaling, relay, Web Remote, and UI code is written 100% clean-room without copying AGPL-3.0 sources.",
      "cta.title": "Ready to Own Your Self-Hosted Remote Desktop Stack?",
      "cta.subtitle":
        "100% open-source, zero subscription fees, and lightweight single-binary deployment. Star the repo or open an issue on GitHub.",
      "cta.star": "Star on GitHub",
      "cta.docs": "Read Full Documentation",
      "footer.desc":
        "Open-source, lightweight, single-binary RustDesk full-stack self-hosted control plane with clean-room signaling and relay.",
      "footer.colDocs": "Documentation",
      "footer.readmeZh": "Chinese Guide (README)",
      "footer.readmeEn": "English Documentation",
      "footer.httpsGuide": "HTTPS Reverse Proxy Guide",
      "footer.deployTemplates": "TrueNAS / Caddy / 1Panel Templates",
      "footer.releases": "Releases & Binaries",
      "footer.colCommunity": "Community & Open Source",
      "footer.issues": "Issue Tracker",
      "footer.disclaimer":
        "Independent Project & Trademark Disclaimer: RustDeck is an independent third-party open-source project released under the Apache License 2.0 and is not affiliated with, associated with, sponsored by, or endorsed by the official RustDesk team or Purslane Tech Pte. Ltd. RustDesk is a registered trademark of Purslane Tech Pte. Ltd. All code and visual assets are written independently from scratch.",
      "common.copy": "Copy",
      "common.copied": "Copied",
      "toast.copied": "Copied command to clipboard",
      "toast.copyFail": "Copy failed — please select manually",
    },
  };

  let currentLang = document.documentElement.getAttribute("data-lang") === "en" ? "en" : "zh-CN";
  let toastTimer = null;

  function t(key) {
    return (I18N[currentLang] && I18N[currentLang][key]) || I18N["zh-CN"][key] || key;
  }

  function showToast(message) {
    const el = document.getElementById("toast");
    if (!el) return;
    el.textContent = message;
    el.classList.add("is-visible");
    window.clearTimeout(toastTimer);
    toastTimer = window.setTimeout(function () {
      el.classList.remove("is-visible");
    }, 2400);
  }

  function applyLanguage(lang, persist) {
    currentLang = lang === "en" ? "en" : "zh-CN";
    document.documentElement.lang = currentLang;
    document.documentElement.setAttribute("data-lang", currentLang);
    if (persist) {
      try {
        localStorage.setItem(LANG_KEY, currentLang);
      } catch (e) {}
    }

    document.title = t("meta.title");
    const metaDesc = document.querySelector('meta[name="description"]');
    if (metaDesc) metaDesc.setAttribute("content", t("meta.desc"));

    const nodes = document.querySelectorAll("[data-i18n]");
    nodes.forEach(function (node) {
      const key = node.getAttribute("data-i18n");
      if (key) node.textContent = t(key);
    });

    const langLabel = document.getElementById("lang-label");
    if (langLabel) {
      langLabel.textContent = currentLang === "zh-CN" ? "EN" : "中文";
    }
    const langBtn = document.getElementById("lang-toggle");
    if (langBtn) {
      langBtn.setAttribute(
        "aria-label",
        currentLang === "zh-CN" ? "Switch to English" : "切换为简体中文"
      );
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
        if (groupName === "showcase" && key && SHOWCASE_URLS[key]) {
          const urlEl = document.getElementById("showcase-url");
          if (urlEl) urlEl.textContent = SHOWCASE_URLS[key];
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

  initLanguageToggle();
  initThemeToggle();
  initTabs();
  initCopyButtons();
  initMobileMenu();
  hydrateGitHubMeta();
})();
