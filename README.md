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

**简体中文** · [English](./README_EN.md)

**开源、轻量、单二进制的 RustDesk 全栈自托管控制平面、内置净室信令/中继与 API 服务器**

原生兼容 RustDesk 桌面端与移动端登录/信令/中继协议 · 内嵌零依赖现代 Web 控制台与免客户端 Web 远控 · 开箱支持 SQLite / PostgreSQL / MySQL

[核心特性](#features) · [Web 控制台](#web-console) · [系统架构](#architecture) · [快速开始](#quick-start) · [客户端接入](#client-setup) · [通知与唤醒](#webhooks-wol) · [多数据库](#multi-db) · [CLI 运维](#cli-ops) · [环境变量](#env-vars)

</div>

---

> [!IMPORTANT]
> **独立项目与商标免责声明 / Independent Project & Trademark Disclaimer**
>
> **RustDeck** 是一个以 **[Apache License 2.0](./LICENSE)** 开源协议发布的独立第三方项目，与 RustDesk 官方团队或 **Purslane Tech Pte. Ltd.** 没有任何隶属、关联、赞助或背书关系。
>
> **RustDesk** 是 **Purslane Tech Pte. Ltd.** 的注册商标。本项目严格基于公开的客户端 HTTP 与线缆协议接口实现互操作，所有后端服务、内置信令/中继引擎、Web 远控引擎、前端界面、数据库模型与视觉资产均为从零独立编写，**未复制、未衍生自官方 AGPL-3.0 仓库的任何源代码或商业闭源组件**。

---

## 为什么选择 RustDeck？

官方开源版 `hbbs` / `hbbr` 仅负责 **ID 注册、NAT 打洞与中继转发**，不包含账号体系、跨设备地址簿同步、策略管控与会话审计。日常多台电脑与手机切换时，往往需要手动记录设备 ID 与密码，也缺少集中安全治理能力。

**RustDeck** 基于 **模块化 Rust (Axum) + SeaORM 多数据库存储** 与 **React 19 + TypeScript + Tailwind CSS Web 控制台** 构建，前端产物在编译期通过 `rust-embed` 直接嵌入单个可执行文件 `rustdeck` 中，零外部运行时依赖、零 CDN 依赖，可独立配合现有 `hbbs`/`hbbr`、公共服务器或内置全栈 Docker Compose 开箱运行。

---

<a id="features"></a>
## ✨ 核心特性一览

| 能力模块 | 核心特性 |
| --- | --- |
| **📡 内置净室信令引擎 & 零信任信令 ACL** | **100% Apache-2.0 独立净室实现**（可选开启 `RUSTDESK_RENDEZVOUS_ENABLED=true`，单二进制完全替代外部 `hbbs`）：原生支持 **`21116/tcp+udp` & `21115/tcp`**、v0/v1 **`KeyExchange`** 加密握手与匿名明文双模直通、UDP/TCP 双轨注册与 `UUID_MISMATCH` 防冒充、**真源 IP 跨公网 IPv4 TCP 与防反射验证 UDP 打洞**、局域网 `LocalAddr` 直连、IPv6、双向 WebRTC SDP/ICE、三端口 NAT 探测与 `21115` 在线状态绿点位图；支持 **`permissive` / `authenticated` / `strict`** 三级信令层零信任 ACL（硬拦截已禁用设备、IP 黑白名单、RBAC 鉴权，并**对已登录的 `view_only` 群组成员向官方未修改桌面客户端注入 2-bit `ControlPermissions` 服务端强制只读掩码**）；指向原有 `hbbs` 的 `id_ed25519` 私钥即可**零重配平滑迁移**。 |
| **🌐 多 `hbbr` 中继池、智能路由 & 内置中继** | 支持在 Web 控制台管理多台外部 `hbbr` 中继节点（带 30 秒后台 TCP 探活与 RTT 测速、控制台手动探活）、按 **Split-Horizon CIDR 内外网分流**、**设备群组绑定专属中继**与确定性加权粘性调度（保障 `REPORTED_RELAYS` 一致性）；同时内置可选的轻量净室中继转发引擎（`RUSTDESK_BUILTIN_RELAY_ENABLED=true`，监听 `21117/tcp`，单容器实现全栈自托管），支持 Key 校验、UUID 30 秒配对、双向原始 TCP 转发、Prometheus 流量指标与控制台一键强踢活跃中继流。 |
| **🖥️ 浏览器内置 Web 远程控制 & 远程终端** | **100% Apache-2.0 独立净室实现**，复用 `21114` 端口，无需在被控电脑安装任何额外软件，直接互操作官方未修改桌面客户端（Windows / macOS / Linux）；后端纯 Rust 轻量加密桥接（**零视频/音频转码**，每路约 1–2 MB 内存 / <1% CPU，局域网直连优先、自动回退 `hbbr` 中继并记录 **`route_reason` 链路诊断原因**）；前端按需懒加载，**双轨硬件解码**（HTTPS / localhost 启用超低延迟 **WebCodecs GPU 硬解**，普通内网 HTTP 自动切换纯前端 **Live WebM MSE 硬解**）；支持 **原生浏览器远程终端 (`/terminal/:id`，全双工 `@xterm/xterm` PTY 桥接)**、**画布拖拽文件直传** & **按需流式文件传输**（零落盘 + 文件审计）、**双向文本与 PNG 图像剪贴板**、**按需 Opus 音频透传**、**远端隐私屏切换**、**断线指数退避自动重连**、**仅存 32 字节预哈希的免密记忆**、**移动端触控板模式与快捷按键条**、**服务端强制只读观看模式 & 防篡改动态水印**、**一次性/限时访客免登分享链接（`/share/:token`，支持访问口令、次数上限、到期自动断开与吊销即时踢断）**、多显示器切换、画质调节、物理扫描码 & 本地 IME 输入、点击同意 / 2FA 与管理员实时强断。 |
| **🔑 OIDC / OAuth2 企业单点登录 (SSO)** | 零重启控制台可视化配置，支持标准 **OIDC Discovery**（Authentik、Keycloak、Authelia、Pocket ID、Casdoor、Azure AD、Google）与纯 OAuth2 手动端点（如 GitHub）；全流程 **PKCE (`S256`)** 保护、**JIT 自动建号**、**`admin_group` 管理员组权限动态同步**与 `(provider, sub)` 稳定绑定（用户名冲突绝不劫持未绑定的本地账号）；**同时支持 Web 控制台一键 SSO 与官方原生 RustDesk 桌面/移动端客户端 SSO 登录**。 |
| **👥 细粒度群组角色与团队治理** | 设备群组支持为每名授权成员独立分配 **`view_only`（服务端强制只读观看）**、**`control`（标准远控）** 与 **`manage`（群组运维：含 WOL 唤醒、踢断会话与生成访客分享链接）** 三级细粒度角色；支持按群组或全局环境变量强制开启 Web 远控防泄密动态水印。 |
| **🔐 原生客户端登录与跨机同步** | 完整兼容 Windows / macOS / Linux / Android / iOS 官方 RustDesk 客户端登录与遥测协议（兼容无 `Content-Type: application/json` 请求头等原生细节）；后台持续上报主机名、OS、CPU、内存与在线心跳，换机登录即可自动同步名下设备；内置可选的纯 Rust **`hbbs` TCP `KeyExchange` 透明握手代理**（同时兼容 v0/v1 加密握手与匿名明文直通），彻底解决新版 1.4.x/1.5.x+ 客户端登录后连接开源 `hbbs` 报 `Failed to secure tcp: deadline has elapsed` 的问题。 |
| **📒 地址簿 v2/v1 与共享权限** | 完整实现现代地址簿 v2 协议并向后兼容老版 `/api/ab` 整包接口；支持登录自动收录个人地址簿（`RUSTDESK_AUTO_ADD_AB`）、别名、ARGB 配色标签、备注，以及多用户共享地址簿（**只读 / 读写 / 完全控制**）与设备群组跨用户授权。 |
| **🛡️ TOTP 2FA、PAT 自动化令牌与静态加密** | 标准 RFC 6238 TOTP 双因素认证（支持原生客户端两步验证，签发 **8 组一次性恢复码**）；支持创建 **最小权限个人访问令牌 PAT（`rdk_pat_...`，SHA-256 哈希存储 + 路由级默认拒绝权限矩阵）** 用于自动化脚本与监控拉取；可选开启 **`RUSTDESK_MASTER_KEY` 静态密钥信封加密**（Blake2b-256 域分离 + XSalsa20-Poly1305 加密保护 2FA/Webhook/OIDC/地址簿密钥，支持 `rustdeck encrypt-secrets` 一键加密旧数据与轮换主密钥）；内置登录防爆破限流、设备 UUID 防篡改校验与活跃会话强踢。 |
| **📊 Prometheus 指标、批量运维与在线率时间线** | 内置标准 **Prometheus `/metrics` 暴露端点**（默认鉴权：支持 `metrics:read` PAT、`RUSTDESK_METRICS_TOKEN` 或管理员令牌，暴露设备/在线/活跃连接/Web 远控/HTTP/登录/WOL 指标）；设备管理支持 **多选机群批量运维**（批量设群组/绑策略/开启离线告警/批量 WOL/批量删除）以及 **单设备 24h/7d/30d 在线率统计与状态跃迁时间线**。 |
| **🎛️ Strategy 策略下发与活跃连接踢断** | 内置 **24 项**客户端配置策略模板（含 RustDesk 1.5.4+ 的 Linux DRM 采集 `allow-drm-capture` 与空闲心跳间隔 `api-idle-heartbeat-interval-seconds` 及其与服务端超时的实时冲突预警），通过心跳按 `modified_at` 增量下发，支持按单设备或设备群组绑定（单设备策略优先于群组策略）并自动过滤客户端受保护项；心跳实时上报活跃远控连接 `conns`，可在控制台随时查看并一键发送 `disconnect` 强制断开指令。 |
| **🔔 Webhook 6 渠道实时通知** | 支持 **通用 JSON (`generic`)**、**Bark**、**Telegram**、**飞书**、**钉钉**、**企业微信** 6 种渠道，覆盖远控连入、账号登录、防爆破限流、重点设备离线与恢复上线 5 类业务事件，支持控制台一键发送测试消息。 |
| **⚡ WOL 局域网唤醒与离线关注** | 纯 Rust 实现 102 字节标准 UDP Magic Packet，支持多种 MAC 地址格式自动规范化与自定义定向广播地址，在设备列表一键唤醒休眠/关机主机；支持为重点设备开启「离线告警关注」，后台每 30 秒巡检状态变化并推送告警。 |
| **📦 JSON 备份恢复 & CSV 审计导出** | 管理员可导出和导入 JSON 配置快照（中继池节点、策略、群组与成员角色/水印、设备与 WOL 配置、地址簿/标签、Webhook）。默认脱敏地址簿凭据与 Webhook URL、密钥，仅在显式请求 `?include_secrets=true` 时包含这些敏感信息。**始终排除用户密码哈希、TOTP 密钥和 Token**。导入采用事务内幂等 Upsert。审计日志记录登录、远控连接、文件传输与安全告警，支持数据库级分页筛选与 **UTF-8 BOM CSV** 导出（Excel 打开不乱码）。 |
| **📲 多端接入向导、静默部署脚本 & 扫码导入** | Web 控制台内置交互式「客户端接入」向导，即时生成 Windows / macOS / Linux 一键导入配置串、`rustdesk--<config>.exe` 免配置安装包名、`--config` 命令、**Windows (`.ps1`) / macOS (`.sh`) / Linux (`.sh`) 静默批量部署脚本**（支持自动下载安装与仅本地拼接的可选无人值守密码，一键复制或下载），以及由服务端离线渲染的高对比度 **`config=` SVG 二维码**供 Android / iOS 扫码导入。 |
| **🎨 现代离线 Web 控制台 & SSE 实时推送** | 编译期通过 `rust-embed` 内嵌 React 19 SPA（零 CDN 依赖，支持离线内网秒开）；内置 **SSE 实时事件推送 (`/api/console/events`)**、**在线优先 A–Z 确定性稳定排序**、**直连/中继原因透视徽章**、侧栏/总览版本展示与可选的 **GitHub Release 新版本检测 (`RUSTDESK_UPDATE_CHECK`)**；提供 **中/英文多语言切换**、无闪烁 **浅色 / 深色 / 跟随系统** 三态主题切换与 **`Ctrl+K` / `⌘K` 全局命令面板**。 |
| **🗄️ 多数据库支持 & 单二进制部署** | 基于 SeaORM 异步存储层，默认零配置嵌入式 **SQLite (WAL)**，无缝支持 **PostgreSQL** 与 **MySQL / MariaDB**；首次启动自动建表与跨方言迁移，旧版 SQLite 自动无损升级，并内置 `migrate-data` 一键跨库迁移工具。 |

---

<a id="web-console"></a>
## 🖥️ Web 控制台功能导览

`RustDeck` 编译期直接内嵌 React 19 + TypeScript + Tailwind CSS v4 控制台，打开 `http://<服务器>:21114/` 即可离线秒开：

- **中/英文多语言切换（支持浏览器语言自动探测与可扩展词典）**：支持 **简体中文 / English** 一键无刷新切换（登录页与顶栏均有语言切换器），首次访问自动探测浏览器语言并持久化偏好，采用强类型可扩展词典结构。
- **三态无闪烁自适应主题**：支持 **浅色 / 深色 / 跟随系统** 一键切换（登录页右上角与顶栏均有切换器），通过渲染前脚本避免白屏闪烁，二维码区域双主题下锁定纯白底确保手机秒扫。
- **SSE 实时刷新 & 确定性稳定排序**：通过 `/api/console/events` 实时推送设备上下线与会话变动，设备/地址簿/用户/群组/策略等列表默认按「在线优先 + A–Z」稳定排序，彻底杜绝刷新跳动；管理员可在总览页一键检测新版本发布（支持离线环境关闭）。
- **`Ctrl+K` / `⌘K` 全局命令面板**：随时呼出快速跳转全部页面、按主机名或 RustDesk ID 模糊搜索设备并一键复制 ID、切换主题、修改密码或复制 API 地址。

| 总览仪表盘（深色主题） | 总览仪表盘（浅色主题） |
| :---: | :---: |
| ![Dashboard Dark](docs/screenshots/dashboard-dark.png) | ![Dashboard Light](docs/screenshots/dashboard-light.png) |
| **设备机群管理（在线优先 · 稳定排序）** | **客户端接入向导 & 离线 SVG 二维码** |
| ![Devices Fleet](docs/screenshots/devices-dark.png) | ![Client Setup Wizard](docs/screenshots/setup-dark.png) |

| 页面模块 | 路由 | 主要功能 |
| --- | --- | --- |
| **总览仪表盘** | `/` | 设备在线/总数统计、当前数据库引擎（`SQLite`/`PostgreSQL`/`MySQL`）与安全状态徽章、实时活跃远控连接与一键强断、最近设备快捷连接 |
| **设备管理** | `/devices` | 在线状态、OS/CPU/内存/版本号、一键认领未绑定设备、归属与群组/策略绑定、MAC 配置与 **WOL 一键唤醒**、重点设备离线关注、活跃连接踢断、一次性访客分享链接、**多选批量运维与设备在线率时间线** |
| **地址簿** | `/address-books` | 个人地址簿与共享地址簿（只读 / 读写 / 完全控制）、ARGB 彩色标签增删改与筛选、设备别名/备注/密码同步 |
| **设备群组** | `/groups` | 跨成员细粒度角色授权（`view_only` / `control` / `manage`）、群组强制画布水印开关、群组默认策略绑定（单设备策略优先于群组策略）、**群组专属优先中继节点绑定** |
| **策略模板** | `/strategies` | 24 项官方客户端安全与权限开关可视化配置（剪贴板/文件/终端/隐私模式/Linux DRM 采集/空闲心跳间隔/批准方式/自动断开/IP 与 ID 白名单），心跳自动增量下发 |
| **安全与 2FA** | `/security` | TOTP 扫码绑定与关闭、8 组一次性恢复码下载、活跃终端会话查看与踢出、**最小权限个人访问令牌 (PAT) 创建与吊销** |
| **用户管理** | `/users` | *(管理员)* 创建/编辑/停用账号、重置密码、角色管理、查看 2FA 状态与应急重置指定用户 2FA |
| **系统与集成** | `/system` | *(管理员)* **内置信令/中继实时状态、活跃中继流查看与一键强踢、多 `hbbr` 中继节点池 CRUD 与手动探活**、6 渠道 Webhook 配置与测试发送、**OIDC / OAuth2 单点登录身份源管理**、全量 JSON 配置导出与幂等恢复导入、CLI 运维命令一键复制速查 |
| **审计日志** | `/audits` | 服务端分页检索（支持登录/连接/文件/告警分类与关键词筛选）、JSON 详情查看、一键导出 UTF-8 BOM CSV |
| **Web 远控、远程终端 & 访客分享** | `/remote/:id`、`/terminal/:id`、`/share/:token` | 独立沉浸式全屏桌面远控、**原生浏览器远程终端 (`@xterm/xterm`)** 与免登访客分享入口（按需懒加载）：双轨 GPU 解码（WebCodecs / Live WebM MSE）、**画布拖拽上传** & 流式文件传输、**双向 PNG 图像剪贴板**、Opus 音频、隐私屏、链路诊断、断线重连、移动端触控板模式、服务端只读模式与防篡改动态水印 |
| **客户端接入** | `/setup` | 交互式配置生成器，一键生成 Windows / macOS / Linux 配置串、**静默批量部署脚本 (`.ps1`/`.sh`)**、`rustdesk--<config>.exe`、`--config` 命令与手机端 `config=` SVG 二维码 |

---

<a id="architecture"></a>
## 🏗️ 系统架构

```mermaid
flowchart LR
    subgraph Clients["RustDesk 原生客户端 (Windows / macOS / Linux / Android / iOS)"]
        C1["办公电脑 / 台式机"]
        C2["笔记本 / 手机移动端"]
    end

    subgraph Browser["浏览器访问"]
        WEB["管理员 / 成员浏览器 (Web 控制台 + Web 远程控制)"]
    end

    subgraph Proxy["可选：公网 HTTPS 反向代理 (Caddy / Nginx :443)"]
        TLS["TLS 终止 + WebSocket 升级 + X-Forwarded-For"]
    end

    subgraph Server["RustDeck 单二进制 (rustdeck · 21114 / 可选 21115-21117)"]
        HTTP["Axum API + rust-embed React 19 Web 控制台 (:21114)"]
        WRC["净室 Web 远控桥接 (零转码 + NaCl E2EE)"]
        RDV["可选：内置净室信令引擎 (:21115 / :21116 TCP+UDP · ACL / 粘性路由)"]
        BRL["可选：内置轻量中继引擎 (:21117 TCP · 流量指标 / 一键踢断)"]
        BG["后台任务: 过期清理 / 离线巡检 / 中继池 30s 探活 / Webhook 派发"]
        DB[("SeaORM 存储层: SQLite (默认) / PostgreSQL / MySQL")]
        HTTP <--> DB
        WRC <--> DB
        RDV <--> DB
        BG <--> DB
    end

    subgraph Relay["可选：多台外部 hbbr 中继池 或 兼容模式外部 hbbs"]
        HBBR["外部 hbbr 中继节点池 (:21117 · 按 CIDR / 群组智能路由)"]
    end

    C1 -- "HTTP/HTTPS (登录/2FA/SSO / 地址簿 / 策略 / 心跳与踢出 / 审计)" --> TLS
    C2 -- "HTTP/HTTPS" --> TLS
    WEB -- "HTTPS + WSS (WebCodecs / Live WebM MSE)" --> TLS
    TLS -- "HTTP/WS :21114" --> HTTP
    HTTP --- WRC
    C1 -. "TCP/UDP :21115-21116 (v0/v1 KeyExchange & 真源 IP 打洞)" .-> RDV
    C2 -. "TCP/UDP :21115-21116" .-> RDV
    C1 -. "TCP :21117 (中继回退)" .-> BRL
    C2 -. "TCP :21117 (多节点中继池)" .-> HBBR
    WRC -. "LAN 直连 / 内置或外部 hbbr 中继" .-> BRL
    WRC -. "信令查询" .-> RDV
```

> **部署灵活度**：`RustDeck` 支持三种无缝演进形态——**① 单容器内置全栈**（`docker-compose.builtin.yml`，零外部 `hbbs`/`hbbr`，一个二进制搞定全部端口 + 零信任信令 ACL + 满血真源 IP 打洞）、**② 内置信令 + 多台外部 `hbbr` 中继池**（高并发企业部署）、或 **③ 仅作为控制平面/API** 搭配已有 `hbbs`/`hbbr` 或公共网络运行。

### 已实现的核心 API 概览

所有原生客户端接口均兼容省略 `Content-Type: application/json` 请求头及地址簿变更返回空 Body (`200 ""`) 等原生协议细节：

| 分类 | 方法与路径 | 说明 |
| --- | --- | --- |
| **认证、2FA 与 SSO** | `GET /api/login-options` | 返回已启用的 OIDC 身份源（`common-oidc/[...]`、`oidc/<name>`），未配置时返回 `[]` |
| | `POST /api/oidc/auth`、`GET /api/oidc/auth-query`、`GET /api/oidc/web/start/{name}`、`GET /api/oidc/callback` | 官方原生 RustDesk 客户端与 Web 控制台统一 PKCE (`S256`) OIDC / OAuth2 单点登录端点 |
| | `POST /api/login` | 账号密码登录 + 防爆破限流；开启 2FA 时触发原生 `tfa_check` 两步验证（支持 TOTP 或恢复码），成功后签发 Bearer Token 并登记设备 |
| | `POST /api/currentUser`、`POST /api/logout` | 获取当前登录用户信息并补全设备归属；注销当前会话并吊销 Token |
| **遥测、策略与审计** | `POST /api/sysinfo`、`POST /api/sysinfo_ver` | 上报主机名、系统用户、OS、CPU、内存与版本号（支持 UUID 防篡改与陌生设备入库开关） |
| | `POST /api/heartbeat` | 设备在线心跳；上报活跃远控连接 `conns`，按需触发 `{"sysinfo": 1}`、下发 `disconnect` 踢出指令及增量 `strategy` 配置 |
| | `POST /api/audit/{conn,file,alarm}`、`PUT /api/audit` | 记录远程连接、文件传输、安全告警审计事件并支持更新备注 |
| **群组与可访问设备** | `GET /api/device-group/accessible`、`GET /api/users`、`GET /api/peers` | 获取当前用户有权访问的设备群组、可见账号与分页设备列表 |
| **地址簿 v2 & v1** | `POST /api/ab/{personal,settings,shared/profiles,peers}`、`POST /api/ab/tags/{guid}` | 现代地址簿 GUID、配置、共享权限、实时关联设备与 ARGB 标签 |
| | `POST/PUT/DELETE /api/ab/peer/*` & `/api/ab/tag/*`、`GET/POST /api/ab` | 地址簿设备与标签增删改（v2）及旧版整包读写兼容（v1） |
| **控制台与健康探针** | `GET /`、`GET /healthz`、`GET /metrics`、`/api/console/*` | 嵌入式 React 19 SPA 控制台、健康检查探针、Prometheus 监控指标端点，以及概览、设备/批量运维/在线率时间线/WOL/活跃踢出、地址簿、群组、策略、用户/2FA/会话/PAT、Webhook、OIDC、JSON 备份恢复、分页审计与 CSV 导出接口 |

---

<a id="quick-start"></a>
## 🚀 快速开始

### 方式一：Docker Compose 一键部署（推荐）

内置三阶段 `Dockerfile` 自动使用 Node 22 编译前端并构建精简 Rust 运行镜像，宿主机无需安装 Node.js 或 Rust。

先克隆仓库并按需复制环境变量模板（**无硬编码默认管理员密码**，首次启动通过一次性 Setup Token 安全初始化）：

```bash
git clone https://github.com/DarrenLuo/rustdeck.git
cd rustdeck
cp .env.example .env
```

根据你的需求任选以下 **5 种内置部署组合**（也可直接连接已有外部数据库）：

#### 1. 单容器内置全栈（推荐！零外部 `hbbs`/`hbbr`）

单个 `rustdeck` 容器直接接管 `21114`（API/Web 控制台/Web 远控）、`21115`（NAT 探测与在线绿点）、`21116/tcp+udp`（内置净室信令、v0/v1 `KeyExchange`、真源 IP 跨公网 P2P 打洞、WebRTC SDP/ICE 与零信任 ACL）以及 `21117/tcp`（内置轻量中继，同时可在 Web 控制台挂载多台外部 `hbbr` 中继池）：

```bash
docker compose -f docker-compose.yml -f docker-compose.builtin.yml up -d

# 查看自动生成的 Ed25519 公钥（填入客户端 Key；默认存放在命名卷 rustdeck_data 的 /data 中）
docker exec rustdeck cat /data/id_ed25519.pub

# 如需叠加内置 PostgreSQL 或 MySQL：
# docker compose -f docker-compose.yml -f docker-compose.builtin.yml --profile postgres up -d
```

> [!TIP]
> **从原有 `hbbs` 零重配平滑迁移**。首次启动前，将旧 `hbbs` 的 `id_ed25519` 和 `id_ed25519.pub` 复制到 `rustdeck_data` 卷根目录或 `RUSTDESK_DATA_VOLUME` 指定的宿主机目录（容器内均为 `/data`）。确保容器用户可读取密钥，现有桌面和移动客户端**无需修改 Key 或其他配置**。

> [!NOTE]
> **非 root 安全运行与数据卷迁移**：官方镜像默认以非 root 用户 **`10001:10001`** 运行（并开启 `no-new-privileges:true`），`docker-compose.yml` 默认使用命名卷 **`rustdeck_data:/data`**，避免全新 Linux 宿主机自动创建 root 属主绑定目录导致启动无写权限。
> - **从早期 `./data:/data` 绑定挂载升级**时，先停机，将 `rustdesk.db*` 和 `id_ed25519*` 迁入目标卷或目录。如果 `./data` 仅存放 RustDeck 数据，可在 `.env` 中设置 `RUSTDESK_DATA_VOLUME=./data` 继续使用，并确保容器用户有读写权限。
> - **自定义 UID/GID** 时，默认卷的属主仍为 `10001:10001`。例如在 TrueNAS SCALE 上，先创建专用数据集并执行 `chown -R 568:568 /mnt/tank/rustdeck-data`，再在 `.env` 中同时设置 `RUSTDESK_UID=568`、`RUSTDESK_GID=568` 和 `RUSTDESK_DATA_VOLUME=/mnt/tank/rustdeck-data`。将 `tank` 换成实际存储池名。

#### 2. 仅运行 RustDeck 控制平面（Standalone，默认 SQLite）

适合已有 `hbbs`/`hbbr` 或使用公共中继服务器的场景：

```bash
docker compose up -d
```

#### 3. 兼容模式：RustDeck + 外部开源 `hbbs` + `hbbr`

拉起 `rustdeck` 与官方开源 `hbbs`/`hbbr` 容器组合：

```bash
docker compose --profile full up -d

# 查看 hbbs 自动生成的公钥（填入客户端 Key 与 .env 中的 RUSTDESK_KEY）
cat ./data/hbbs/id_ed25519.pub
```

> [!TIP]
> **解决新版客户端（1.4.x / 1.5.x+）登录账号后连接开源 `hbbs` 报 `Failed to secure tcp: deadline has elapsed`**：
> 新版客户端登录 API 账号后会在 ID 服务器 TCP 端口主动等待服务端发送 `KeyExchange` 加密握手包，而官方开源版 `hbbs` 不会主动发起该握手，导致双方空等约 18 秒超时。
>
> **RustDeck 内置了纯 Rust `hbbs` `KeyExchange` 透明握手代理**（同时支持 v0 经典流加密、v1 双向派生子密钥、未登录客户端明文直通，以及可选的同端口 UDP 双向透明代理），无需替换官方 `hbbs` 即可根治。按你的网络环境任选其一：
>
> 1. **Docker Compose 同宿主机直出标准 `21116`（无需改路由器）**：
>    将 `hbbs` 的宿主机 TCP 映射 `21116:21116` 移除（保留 `21116:21116/udp` 与 `21115:21115`），改由 `rustdeck` 映射 `21116:21116/tcp` 并只读挂载 `./data/hbbs:/hbbs:ro`，设置：
>    ```env
>    RUSTDESK_HBBS_PROXY_ADDR=0.0.0.0:21116
>    RUSTDESK_HBBS_UPSTREAM=hbbs:21116
>    RUSTDESK_HBBS_KEY_FILE=/hbbs/id_ed25519
>    ```
>    内外网客户端统一填标准 `21116`，路由器规则无需变动。
> 2. **TrueNAS / 已有独立 `hbbs` — 零改路由器（`rustdeck` 接管标准 `21116/tcp+udp`）**：
>    先将原 `hbbs` 的 ID 端口改为内部 `21126`（`21115/tcp` 保持不变），再让 `rustdeck` 映射 **`21116/tcp` + `21116/udp`** 并挂载 `hbbs` 密钥目录（只读挂载到 `/hbbs`，或共享目录挂载到 `/data`）：
>    ```env
>    RUSTDESK_HBBS_PROXY_ADDR=0.0.0.0:21116
>    RUSTDESK_HBBS_UPSTREAM=<hbbs宿主机IP>:21126
>    RUSTDESK_HBBS_KEY_FILE=/hbbs/id_ed25519
>    RUSTDESK_HBBS_PROXY_UDP=true
>    ```
>    路由器保持最标准的 `21114 / 21115 / 21116(TCP+UDP) / 21117` 一行不改，客户端继续填标准 `21116`（在线绿点 `21115/tcp` 天然直达 `hbbs`）。
> 3. **TrueNAS / 已有独立 `hbbs` — 保留原 `hbbs` 在 `21116` 不动（在路由器拆 TCP/UDP）**：
>    为 `rustdeck` 开放 `21126/tcp` 并配置 `RUSTDESK_HBBS_PROXY_ADDR=0.0.0.0:21126`、`RUSTDESK_HBBS_UPSTREAM=<hbbs宿主机IP>:21116`、`RUSTDESK_HBBS_KEY_FILE=/hbbs/id_ed25519`（`RUSTDESK_HBBS_PROXY_UDP=false`），然后在路由器上把公网 `21116/tcp` 转发到 `rustdeck:21126/tcp`，公网 `21116/udp` 保持转发到 `hbbs:21116/udp`，客户端依然填标准 `21116`。
> 4. **客户端直接填写自定义端口（如 `your.domain:21126`）时的端口注意事项**：
>    - RustDesk 客户端会对所填 ID 端口 `N` 同时使用 **`N/tcp`（握手/打洞）**、**`N/udp`（注册/心跳）** 以及 **`(N-1)/tcp`（在线绿点查询与 NAT 类型探测）**；
>    - 若客户端直连 `21126`，必须同时映射 `21126/tcp` + `21126/udp` 并开启 `RUSTDESK_HBBS_PROXY_UDP=true`（此时登录、地址簿、远控均可正常工作）；
>    - 若希望客户端设备卡片上的**在线小绿点**也正常点亮，需额外在路由器上将公网 **`21125/tcp`**（即 `21126 - 1`）直接转发至 `hbbs` 的 `21115/tcp`（`21115` 为明文协议，无需经过 `KeyExchange` 代理；RustDeck Web 控制台的在线状态走 `21114` 心跳，不受此影响）。
>
> **关于代理模式对 P2P 打洞的真实影响**：开源版 `hbbs` 依赖 TCP `21116` 的连接源 IP 协调跨公网 IPv4 打洞，因此**凡经由用户态 TCP 代理转发至原版 `hbbs`（无论是否开启 UDP 代理）**：
> - **同局域网互连**：完全直连，不走中继；
> - **跨公网 IPv4 经典 P2P 打洞**：因 `hbbs` 看到的是代理内网 IP 而无法建立直连，客户端会在约 1 秒后自动平滑回退到你自建的 `hbbr` 中继（`21117/tcp` 满速直连，不经代理）；
> - **IPv6 直连 / 新版 WebRTC P2P**：不依赖 `hbbs` 的 TCP 源 IP，在两端网络支持时仍可直连。

#### 4. RustDeck + 内置 PostgreSQL 16

```bash
# 先在 .env 中设置独立强密码（无默认弱密码，可用 `openssl rand -hex 32` 生成）：
# POSTGRES_PASSWORD=<强密码>
# RUSTDESK_DATABASE_URL=postgres://rustdesk:<强密码>@postgres:5432/rustdesk

docker compose --profile postgres up -d

# 单容器内置全栈 + PostgreSQL（推荐）：
docker compose -f docker-compose.yml -f docker-compose.builtin.yml --profile postgres up -d

# 或搭配外部 hbbs + hbbr：
docker compose --profile postgres --profile full up -d
```

#### 5. RustDeck + 内置 MySQL 8.4

```bash
# 先在 .env 中设置独立强密码（无默认弱密码，请分别生成两个密码）：
# MYSQL_ROOT_PASSWORD=<root强密码>
# MYSQL_PASSWORD=<应用强密码>
# RUSTDESK_DATABASE_URL=mysql://rustdesk:<应用强密码>@mysql:3306/rustdesk

docker compose --profile mysql up -d

# 单容器内置全栈 + MySQL（推荐）：
docker compose -f docker-compose.yml -f docker-compose.builtin.yml --profile mysql up -d

# 或搭配外部 hbbs + hbbr：
docker compose --profile mysql --profile full up -d
```

> 若连接**已有外部 PostgreSQL / MySQL / MariaDB**，只需在 `.env` 中填入外部 `RUSTDESK_DATABASE_URL`，直接运行 `docker compose up -d`（或 `--profile full`）即可。

> **预构建镜像**：GitHub Actions 会自动构建 `linux/amd64` 与 `linux/arm64` 多架构镜像并发布至 GHCR（正式发布版为 `ghcr.io/darrenluo/rustdeck:latest`，`main` 分支最新构建为 `ghcr.io/darrenluo/rustdeck:edge`），也可直接在 [GitHub Releases](https://github.com/DarrenLuo/rustdeck/releases) 下载各平台预编译单二进制包。

启动后验证健康检查：

```bash
curl http://127.0.0.1:21114/healthz
# 预期返回: {"status":"ok"}
```

**首次安全初始化（无默认账密）**：空库首次启动会在日志中打印一次性高熵 **Setup Token**（防公网抢注）：

```bash
# 查看首次启动生成的 Setup Token
docker logs rustdeck
```

浏览器打开 `http://<你的服务器IP>:21114/` 自动进入**首次初始化向导**，输入日志中的 Setup Token 即可创建首位管理员账号（密码至少 8 位）并自动登录；创建完成后初始化接口永久关闭。也可直接在服务端通过 CLI 完成：

```bash
docker exec -it rustdeck rustdeck init-admin --user admin --password "YourStrongPassword123"
```

---

### 方式二：本地单二进制 `rustdeck` 与 `.env` 自动探测

`rustdeck` 为完全自包含的单文件可执行程序（内嵌全部 Web 控制台静态资源与 SQLite 引擎），启动时会在初始化日志与异步运行时**之前**自动探测并加载 `.env` 文件（因此在 `.env` 中配置 `RUST_LOG` 同样生效）：

1. **`.env` 自动查找顺序**（命中第一个即停止，均不存在时静默跳过）：
   - `--env-file <路径>` 命令行参数，或系统环境变量 `RUSTDESK_ENV_FILE`（**显式指定时文件必须存在**，否则启动报错退出）
   - 当前工作目录 `./.env`
   - 可执行文件同目录 `<exe_dir>/.env`（适合直接运行或通过 systemd / 计划任务以绝对路径启动）
2. **配置生效优先级（从高到低）**：
   `命令行参数 (CLI) > 系统环境变量 (OS Env) > .env 文件 > 内置默认值 (Default)`
   `.env` **永远不会覆盖**已存在的系统环境变量。
3. **运行示例**：

```bash
# Linux / macOS
cp .env.example .env
./rustdeck                # 自动加载 ./.env 或 <exe_dir>/.env
./rustdeck --help         # 查看全部 CLI 参数与运维子命令

# Windows PowerShell
Copy-Item .env.example .env
.\target\release\rustdeck.exe
.\target\release\rustdeck.exe --help
```

---

### 方式三：从源码构建 React 19 + Rust 单二进制

环境要求：
- Vite 8 构建支持 Node.js 20.19+（20.x）或 22.12+。运行 `npm run test:unit` 需要 **Node.js >= 22.12**（使用 `--experimental-strip-types`）。
- **Rust >= 1.94**（项目使用 Rust `edition = "2024"` 与 SeaORM 2.0）；SQLite 已内置，PostgreSQL 与 MySQL 驱动均采用纯 Rust 异步 TLS 实现，无需安装系统级数据库开发库。

#### 编译生产版单二进制（先构建前端，再编译 Rust）

因为 Rust 编译期通过 `rust-embed` 嵌入 `web/dist/` 目录，**首次编译或修改前端后必须先构建前端**：

```bash
# 克隆源码
git clone https://github.com/DarrenLuo/rustdeck.git
cd rustdeck

# 第一步：安装前端依赖并构建生产包到 web/dist/
cd web
npm ci
npm run build
cd ..

# 第二步：编译发布版单二进制（前端与 SQLite 全部内嵌，运行时无需 web/ 目录）
cargo build --release --locked

# 第三步：运行服务
./target/release/rustdeck
```

#### 前后端联调开发模式 & 自动化测试

```bash
# 终端 1（项目根目录）：启动 RustDeck 服务（首次需先执行一次前端 build 生成 web/dist/）
cargo run

# 终端 2（web 目录）：启动 Vite 开发服务器（支持 HMR 热更新，/api（含 WebSocket）与 /healthz 自动代理至 127.0.0.1:21114）
cd web && npm run dev

# 从项目根目录运行类型检查、前后端单元测试和 11 套领域集成测试
cd web && npm run typecheck && npm run test:unit && cd ..
cargo test --locked
```

---

<a id="client-setup"></a>
## 📱 客户端接入指南

### 推荐：使用 Web 控制台「客户端接入」向导一键导入

在 `.env` 中填入自建服务器的 `RUSTDESK_ID_SERVER`、`RUSTDESK_RELAY_SERVER` 与 `RUSTDESK_KEY`（或在控制台页面在线填写），进入 **「客户端接入」** 即可即时生成：

- **Windows / macOS / Linux 桌面端**：
  - 一键复制配置字符串，在客户端「网络 -> ID/中继服务器」点击导入；
  - 生成免配置安装包命名 `rustdesk--<config>.exe`（Windows 双击安装自动写入配置）；
  - 一键复制各平台 `--config` 命令行初始化指令。
- **Android / iOS 移动端**：
  - 在 RustDesk App「设置 -> ID/中继服务器」点击扫码图标，直接扫描控制台离线生成的 **`config=` 高对比度 SVG 二维码** 一键配置完成。

### 手动配置步骤

- **桌面端（Windows / macOS / Linux）**：
  1. 打开 RustDesk 客户端，进入 **设置 (Settings) -> 网络 (Network)** 并点击 **解锁网络设置**。
  2. 打开 **ID/中继服务器**：
     - **API 服务器**：内网/IP 直连填 `http://<你的服务器IP>:21114`；公网 HTTPS 填 `https://rd.example.com`（**不要加 `:21114`**，见下方避坑提示）。
     - **ID 服务器 / 中继服务器 / Key**（可选）：若启用了 `--profile full` 或已有自建 `hbbs`/`hbbr`，分别填入域名/IP 与 `id_ed25519.pub` 公钥内容；若留空则通过公共网络中继，同时使用 RustDeck 管理账号与地址簿。
  3. 点击 **应用**，返回主界面点击 **登录**（如已开启 2FA，在验证码框输入 6 位 TOTP 动态码或恢复码）。
- **移动端（Android / iOS）**：
  1. 打开 RustDesk App，进入 **设置 -> ID/中继服务器**，扫码或手动填入 API 服务器及可选 ID/中继服务器与 Key 后保存。
  2. 登录账号即可实时看到名下全部电脑与地址簿设备。

### 两个关键机制提示

1. **ID 服务器自动推导 API 服务器**：当你在客户端填写了自建 `ID 服务器`（默认 `21116`）但将 `API 服务器` 留空时，官方客户端会自动将端口减 2 推导为 `http://<ID服务器>:21114`。若启用了 **HTTPS** 或将 RustDeck 与 `hbbs` 分离部署，请务必**显式填写 `API 服务器`**。
2. **「在线绿点」来源差异**：
   - **客户端内的实时绿点**：由客户端直连 `hbbs` 的 **TCP `21115`** 端口探测决定（自建 `hbbs` 时请确保防火墙放行 `21115/tcp`）。
   - **Web 控制台内的在线绿点**：由客户端定时上报 `POST /api/heartbeat` 决定，超过 `RUSTDESK_ONLINE_TIMEOUT_SECS`（默认 90 秒）未收到心跳即判定离线。

---

### HTTPS 反向代理配置（Caddy & Nginx）

> [!TIP]
> **HomeLab / 家庭宽带（无 80/443 端口）与一键模板**：详见完整专题指南 **[HomeLab HTTPS 反向代理实战指南 (`docs/https-reverse-proxy.md`)](./docs/https-reverse-proxy.md)**（涵盖 Cloudflare DNS-01 证书申请、Nginx Proxy Manager Plus、Caddy、群晖 DSM、1Panel 以及 WebSocket/SSE 禁用缓冲配置），开箱即用的编排模板位于 **[`deploy/`](./deploy/)** 目录（含 TrueNAS SCALE、Caddy 一体化与 1Panel 模板）。

> [!WARNING]
> **避坑提示：官方客户端 `:21114` HTTPS 端口剥离规则**
>
> RustDesk 客户端内置规则：当 `API 服务器` 以 `https://` 开头且以 `:21114` 结尾时，客户端会自动删去 `:21114` 并改连标准 **443** 端口。因此公网 HTTPS 反代请**务必使用标准 443 端口**（如 `https://rd.example.com`），不要把 HTTPS 挂在 `:21114` 上。

#### Caddy 示例（自动申请与续期 TLS 证书）

```caddyfile
rd.example.com {
    reverse_proxy 127.0.0.1:21114 {
        flush_interval -1
        header_up X-Real-IP {remote_host}
        header_up X-Forwarded-For {remote_host}
    }
}
```

#### Nginx 示例（含 Web 远控 WebSocket 透传）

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

> 使用上述宿主机反代时，在 `.env` 中设置 `RUSTDESK_API_HOST_PORT=127.0.0.1:21114`，将 `21114` 仅绑定到回环地址。确认只有可信反代能访问该端口后，再设置 **`RUSTDESK_TRUST_PROXY=true`** 和 `RUSTDESK_PUBLIC_URL=https://rd.example.com`（替换为实际公网来源）。

### 防火墙端口参考

| 端口 | 协议 | 所属服务 | 用途 |
| --- | --- | --- | --- |
| `443` | TCP | Caddy / Nginx | 推荐的公网 HTTPS API 与 Web 控制台入口 |
| `21114` | TCP | `rustdeck` | HTTP API、Web 控制台与内置 Web 远控（公网建议仅监听 `127.0.0.1` + 反代走 443） |
| `21115` | TCP | `rustdeck`（内置） / `hbbs`（外部） | NAT 类型测试与客户端在线绿点查询 |
| `21116` | TCP & UDP | `rustdeck`（内置） / `hbbs`（外部） | ID 注册、心跳保活、`KeyExchange` 与 TCP/UDP 打洞（TCP 与 UDP 均需放行） |
| `21117` | TCP | `rustdeck`（内置） / `hbbr`（外部） | P2P 打洞失败时的流量中继转发（亦可在控制台挂载多台外部 `hbbr`） |
| `21118` / `21119` | TCP | 仅外部 `hbbs`/`hbbr` | 上游官方镜像自带的 WebSocket 端口（RustDeck 内置模式与 Web 远控均不使用，无需放行） |

---

<a id="webhooks-wol"></a>
## 🔔 Webhook 实时通知、⚡ WOL 唤醒与 📦 备份导出

### 1. Webhook 6 渠道通知配置

在控制台 **「系统与集成」**（`/system`）中可添加多个通知渠道并点击 **「发送测试」** 即时验证，支持 5 类订阅事件：`conn_incoming`（远控连入）、`login_success`（账号登录）、`login_rate_limited`（防爆破限流告警）、`device_offline`（重点设备离线）、`device_online`（重点设备恢复上线）。

| 渠道 (`provider`) | `URL` 填写示例 | `Secret` 字段用途 |
| --- | --- | --- |
| **通用 JSON (`generic`)** | `https://example.com/webhook` | 可选，自动附带 `X-Webhook-Secret` 请求头 |
| **Bark (`bark`)** | `https://api.day.app/<你的DeviceKey>` | 可选，发送 `{ title, body, group: "RustDeck" }` |
| **Telegram (`telegram`)** | `https://api.telegram.org/bot<TOKEN>/sendMessage` | **必填**，填写目标 `chat_id` |
| **飞书 (`feishu`)** | `https://open.feishu.cn/open-apis/bot/v2/hook/<KEY>` | 可选（附带请求头） |
| **钉钉 (`dingtalk`)** | `https://oapi.dingtalk.com/robot/send?access_token=<TOKEN>` | 可选（附带请求头） |
| **企业微信 (`wecom`)** | `https://qyapi.weixin.qq.com/cgi-bin/webhook/send?key=<KEY>` | 可选（附带请求头） |

### 2. WOL 局域网网络唤醒与离线关注

- 若 `RustDeck` 部署在家庭 NAS / 软路由等与受控主机同局域网的环境，在 **「设备管理」** 编辑设备填入 `MAC 地址`（支持 `AA:BB:CC:DD:EE:FF`、`AA-BB-...` 等格式，自动规范化）与可选 `WOL 广播地址`（默认 `255.255.255.255:9`），即可一键发送 102 字节 UDP Magic Packet 唤醒关机/休眠设备。
- 勾选 **「离线告警关注」** 后，后台每 30 秒巡检一次状态变化：设备离线超过 `RUSTDESK_ONLINE_TIMEOUT_SECS` 时触发一次 `device_offline` 通知，恢复在线后触发 `device_online` 恢复通知。

### 3. 全量 JSON 备份导入与审计 CSV 导出

- **配置快照备份**：在 **「系统与集成」**（`/system`）一键导出 `rustdeck-backup-YYYYMMDD.json`（包含中继池节点、策略、群组与成员角色/水印设置、设备与 WOL 配置、个人/共享地址簿与标签、Webhook；**绝不导出用户密码哈希、TOTP 密钥或 Token**）；导入采用事务内幂等 Upsert，适合迁移或灾备恢复。
  > [!WARNING]
  > 默认导出会脱敏地址簿凭据、Webhook URL 和密钥。只有显式请求 `GET /api/console/backup/export?include_secrets=true` 时，快照才包含这些敏感信息，其中已保存的设备密码和 Webhook 密钥为明文。请加密并离线保管此类快照。
- **审计日志导出**：在 **「审计日志」** 支持按类型与关键词分页检索，并一键导出带 UTF-8 BOM 的 `rustdeck-audits.csv`（最多 5,000 条，Excel 直接打开中文不乱码）。

---

<a id="multi-db"></a>
## 🗄️ 多数据库支持与 `migrate-data` 一键迁库

RustDeck 基于 **SeaORM** 异步存储层，开箱默认零配置嵌入式 **SQLite (WAL)**，同时原生支持 **PostgreSQL** 与 **MySQL / MariaDB**。启动时会自动建表并执行跨方言迁移，日志中自动脱敏数据库密码（替换为 `***`），控制台概览页会直观显示当前生效的存储引擎（`sqlite` / `postgres` / `mysql`）。

### 连接串格式（`RUSTDESK_DATABASE_URL`）

当 `RUSTDESK_DATABASE_URL` 留空时自动回退至 `RUSTDESK_API_DB`（本地默认 `./data/rustdesk.db`，Docker 默认 `/data/rustdesk.db`）：

| 数据库 | `RUSTDESK_DATABASE_URL` 示例 | 说明 |
| --- | --- | --- |
| **SQLite（默认）** | *(留空)* 或 `sqlite://./data/rustdesk.db?mode=rwc` | 留空即回退至 `RUSTDESK_API_DB`；支持 `:memory:` / `sqlite::memory:` |
| **PostgreSQL** | `postgres://user:pass@127.0.0.1:5432/rustdesk` | 推荐 PostgreSQL 14+；自动规范化 `postgresql://` 前缀 |
| **MySQL / MariaDB** | `mysql://user:pass@127.0.0.1:3306/rustdesk` | 推荐 MySQL 8.0+ / MariaDB 10.6+；兼容 `mariadb://`，建议库字符集 `utf8mb4` |

> 使用外部 PostgreSQL / MySQL / MariaDB 前，只需提前创建空库（如 `CREATE DATABASE rustdesk;`）并授予建表与读写权限即可。可通过 `RUSTDESK_DB_MAX_CONNECTIONS`（默认 `16`）与 `RUSTDESK_DB_MIN_CONNECTIONS`（默认 `1`）调整连接池大小。

### 跨数据库一键无损迁移（`migrate-data`）

从初期 SQLite 平滑升级至 PostgreSQL / MySQL（或在数据库引擎之间迁移）时，可直接使用单二进制内置的 `migrate-data` 子命令，在事务内按外键拓扑顺序完整复制**全部 20 张表**、保留原始主键 ID，并在目标为 PostgreSQL 时自动重置自增序列：

```bash
# 将本地 SQLite 数据无损迁移到 PostgreSQL（--clear-target 会在导入前先清空目标库）
./rustdeck migrate-data \
  --from sqlite://./data/rustdesk.db \
  --to postgres://rustdesk:password@127.0.0.1:5432/rustdesk \
  --clear-target
```

> **升级兼容性与单节点说明**：已有旧版 SQLite 数据库文件（升级前创建的 `rustdesk.db`）首次启动新版本时会自动安全迁移，零数据丢失。为保证心跳与登录限流的低延迟，活跃连接内存态（`live_conns`）与防爆破滑动窗口驻留在进程内存中，因此外部数据库定位为单实例持久化方案。

---

<a id="cli-ops"></a>
## 🛠️ 应急 CLI 运维命令

所有 CLI 子命令均遵循 `.env` 自动探测规则，也可显式通过 `--db` 或 `--database-url` 指定目标数据库：

```bash
# 0. 空库首次创建管理员账号（推荐通过 --password-stdin 避免密码出现在进程参数列表中）
printf '%s\n' '<你的强密码>' | ./rustdeck init-admin --user admin --password-stdin --display-name "Administrator"

# 1. 紧急重置指定用户密码，并立即吊销该用户所有已登录终端的 Token 与待完成 2FA 挑战
printf '%s\n' '<新强密码>' | ./rustdeck reset-password --user admin --password-stdin

# 2. 紧急解除指定用户的 TOTP 2FA（手机丢失且 8 组恢复码均遗失时使用）
./rustdeck reset-2fa --user admin

# 3. 跨数据库引擎全量无损迁移（源 SQLite 以只读校验打开，--clear-target 默认拒绝空源覆盖非空库）
./rustdeck migrate-data \
  --from sqlite://./data/rustdesk.db \
  --to mysql://rustdesk:password@127.0.0.1:3306/rustdesk \
  --clear-target

# 4. 首次加密历史明文敏感字段，或在短暂停写维护窗口内轮换主密钥（缺少新密钥默认拒绝静默解密，需显式 --allow-plaintext-decrypt）
./rustdeck encrypt-secrets --master-key <新64位Hex或Base64密钥>
printf '%s\n' '<旧密钥>' | ./rustdeck encrypt-secrets --old-key-stdin --master-key <新密钥>
```

Docker Compose 部署环境下可直接通过容器执行：

```bash
printf '%s\n' '<你的强密码>' | docker exec -i rustdeck rustdeck init-admin --user admin --password-stdin
printf '%s\n' '<新强密码>' | docker exec -i rustdeck rustdeck reset-password --user admin --password-stdin
docker exec -it rustdeck rustdeck reset-2fa --user admin
```

### 公网部署安全建议

1. **零默认凭据安全初始化**：RustDeck 不再内置默认管理员账号密码。首次部署后请通过启动日志中的一次性 `Setup Token`（或在容器内执行 `rustdeck init-admin --password-stdin`）创建强密码管理员账号。
2. **开启 TOTP 2FA 并离线保管恢复码**：通过控制台左侧 **「安全与 2FA」** 或顶栏状态胶囊绑定身份验证器，妥善保存 8 组一次性恢复码。
3. **启用 HTTPS 与安全加固选项**：公网务必经由 Caddy/Nginx 443 端口提供 TLS，配置 `RUSTDESK_TRUST_PROXY=true`（直连务必保持 `false`）与 `RUSTDESK_PUBLIC_URL=https://rd.example.com`（固定 OIDC 规范回调地址），按需设置 `RUSTDESK_ALLOW_UNBOUND_REGISTER=false` 阻止公网扫描器写入陌生设备；`RUSTDESK_CORS_ORIGIN` 默认已收紧为仅同源，Webhook/OIDC 出站默认拦截回环与云元数据地址并允许局域网 RFC1918 服务（同机 `localhost` IdP/机器人可显式设置 `RUSTDESK_ALLOW_PRIVATE_OUTBOUND=true`）。
4. **定期备份配置与密钥**。控制台导出的 JSON 快照默认脱敏，仅在显式请求 `?include_secrets=true` 时包含敏感凭据，此时请加密保存。同时备份数据库文件（或使用 `pg_dump`/`mysqldump`）与 Ed25519 信令密钥（内置模式为容器内的 `/data/id_ed25519*`，外挂 `hbbs` 模式为 `./data/hbbs/id_ed25519*`）。
5. **非 root 最小权限运行**。容器默认以 `10001:10001` 运行。自定义 `RUSTDESK_UID` 和 `RUSTDESK_GID` 时，将 `RUSTDESK_DATA_VOLUME` 设为该用户可写的专用宿主机目录。

---

<a id="env-vars"></a>
## ⚙️ 完整环境变量参考表

所有核心配置项均同时支持 **CLI 参数**、**系统环境变量** 与 **`.env` 文件**（详见 [`.env.example`](./.env.example)），以下与 `src/config.rs` 中的 **44 个核心配置项**一一对应（不再通过环境变量预设默认管理员账密，且敏感项均启用 `hide_env_values` 避免 `--help` 泄漏）：

| 环境变量 | CLI 参数 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `RUSTDESK_ENV_FILE` | `--env-file` | *(自动探测)* | 可选，显式指定 `.env` 文件路径（优先级最高，指定路径不存在将拒绝启动） |
| `RUSTDESK_API_ADDR` | `--addr` | `0.0.0.0:21114` | HTTP 监听地址与端口（Docker 容器内固定为 `0.0.0.0:21114`） |
| `RUSTDESK_API_DB` | `--db` | `./data/rustdesk.db` | SQLite 数据库文件路径（当 `RUSTDESK_DATABASE_URL` 留空时生效；Docker 内为 `/data/rustdesk.db`） |
| `RUSTDESK_DATABASE_URL` | `--database-url` | *(未设置)* | 可选，多数据库连接串（支持 `sqlite://`、`postgres://`/`postgresql://`、`mysql://`/`mariadb://`；留空回退 `RUSTDESK_API_DB`） |
| `RUSTDESK_DB_MAX_CONNECTIONS` | `--db-max-connections` | `16` | 数据库连接池最大连接数（适用于 PostgreSQL / MySQL；SQLite 自动限制安全并发） |
| `RUSTDESK_DB_MIN_CONNECTIONS` | `--db-min-connections` | `1` | 数据库连接池最小空闲连接数 |
| `RUSTDESK_AUTO_ADD_AB` | `--auto-add-ab` | `true` | 设备登录时是否自动加入用户个人地址簿（`true` / `false`） |
| `RUSTDESK_TOKEN_TTL_DAYS` | `--token-ttl-days` | `90` | 登录 Access Token 有效天数（最小 `1`） |
| `RUSTDESK_ONLINE_TIMEOUT_SECS` | `--online-timeout-secs` | `90` | Web 控制台判定设备在线的心跳超时时间（秒，最小 `10`） |
| `RUSTDESK_ID_SERVER` | `--id-server` | `""` | 可选，用于「客户端接入」向导生成桌面端命令与手机二维码的 ID 服务器地址 |
| `RUSTDESK_RELAY_SERVER` | `--relay-server` | `""` | 可选，用于「客户端接入」向导展示与配置生成的中继服务器地址 |
| `RUSTDESK_KEY` | `--key` | `""` | 可选，用于「客户端接入」向导展示与配置生成的 Ed25519 公钥（留空时，若启用了内置信令/中继或外挂 `hbbs` 代理会自动从对应私钥文件派生） |
| `RUSTDESK_TRUST_PROXY` | `--trust-proxy` | `false` | 是否信任反代透传的 `X-Forwarded-For` / `X-Real-IP`（仅位于受信任 Caddy/Nginx 后设为 `true`） |
| `RUSTDESK_ALLOW_UNBOUND_REGISTER` | `--allow-unbound-register` | `true` | 是否允许未绑定陌生设备通过 `/api/sysinfo` / `/api/heartbeat` 自动入库（公网私有部署建议 `false`） |
| `RUSTDESK_AUDIT_RETENTION_DAYS` | `--audit-retention-days` | `90` | 审计日志自动保留天数（每小时后台清理过期 Token、2FA 挑战与超期审计；设 `0` 永久保留审计） |
| `RUSTDESK_CORS_ORIGIN` | `--cors-origin` | `""` | 允许的 CORS Origin（默认留空仅允许同源访问；如需跨源可显式设为逗号分隔域名列表或 `*`） |
| `RUSTDESK_PUBLIC_URL` | `--public-url` | `""` | 可选，规范公网访问地址（如 `https://rd.example.com`）；设置后 OIDC `redirect_uri` 强制使用此域名，防止 `Host` / `apiDomain` 篡改 |
| `RUSTDESK_ALLOW_PRIVATE_OUTBOUND` | `--allow-private-outbound` | `false` | 是否放行 Webhook 与 OIDC 出站访问本机回环/链路本地 IP（默认 `false` 拦截回环与云元数据防 SSRF，同时允许局域网 RFC1918 服务并尊重代理；仅同机 `localhost` 集成需设为 `true`） |
| `RUSTDESK_MAX_BODY_BYTES` | `--max-body-bytes` | `2097152` | 单个 HTTP 请求体最大字节数（默认 `2 MiB`，最小 `65536`） |
| `RUSTDESK_RENDEZVOUS_ENABLED` | `--rendezvous-enabled` | `false` | 是否启用内置净室 Rendezvous 信令引擎（完全替代外部 `hbbs`，与 `RUSTDESK_HBBS_PROXY_ADDR` 互斥） |
| `RUSTDESK_RENDEZVOUS_ADDR` | `--rendezvous-addr` | `0.0.0.0:21116` | 内置信令 TCP + UDP 监听地址（标准端口 `21116`） |
| `RUSTDESK_RENDEZVOUS_NAT_PORT` | `--rendezvous-nat-port` | `0` | NAT 探测与客户端在线状态绿点 TCP 端口（`0` 表示自动取信令端口 `- 1`，即 `21115`） |
| `RUSTDESK_RENDEZVOUS_KEY_FILE` | `--rendezvous-key-file` | `./data/id_ed25519` | Ed25519 私钥路径或目录（指向原有 `hbbs` 密钥可零重配迁移；不存在时自动生成兼容密钥对） |
| `RUSTDESK_RENDEZVOUS_REQUIRE_KEY` | `--rendezvous-require-key` | `true` | 是否在信令打洞与内置中继握手时强制校验客户端公钥 Key（防公网蹭用） |
| `RUSTDESK_RENDEZVOUS_ACL_MODE` | `--rendezvous-acl-mode` | `permissive` | 信令层 ACL 模式：`permissive`（Key/IP/拦截禁用设备）、`authenticated`（需登录会话）、`strict`（完整 RBAC 授权）；所有模式下对已登录的 `view_only` 群组成员均会注入原生 2-bit 只读 `ControlPermissions` 掩码 |
| `RUSTDESK_RENDEZVOUS_LAN_CIDRS` | `--rendezvous-lan-cidrs` | `""` | 可选，逗号分隔的内网 CIDR 列表（用于 Split-Horizon 内外网中继分流，如 `10.0.0.0/8,192.168.0.0/16`） |
| `RUSTDESK_RENDEZVOUS_ALWAYS_RELAY` | `--rendezvous-always-relay` | `false` | 是否强制全部连接走中继转发（禁用 P2P 打洞） |
| `RUSTDESK_RENDEZVOUS_IP_ALLOWLIST` | `--rendezvous-ip-allowlist` | `""` | 可选，信令层 IP/CIDR 白名单（逗号分隔；留空允许全部） |
| `RUSTDESK_RENDEZVOUS_IP_DENYLIST` | `--rendezvous-ip-denylist` | `""` | 可选，信令层 IP/CIDR 黑名单（逗号分隔） |
| `RUSTDESK_BUILTIN_RELAY_ENABLED` | `--builtin-relay-enabled` | `false` | 是否启用内置轻量净室中继引擎（单容器替代外部 `hbbr`，监听 TCP `21117`） |
| `RUSTDESK_BUILTIN_RELAY_ADDR` | `--builtin-relay-addr` | `0.0.0.0:21117` | 内置中继 TCP 监听地址 |
| `RUSTDESK_BUILTIN_RELAY_PUBLIC_HOST` | `--builtin-relay-public-host` | `""` | 可选，向客户端通告的内置中继公网 `host:port`（留空自动回退 `RUSTDESK_RELAY_SERVER` / `RUSTDESK_ID_SERVER`） |
| `RUSTDESK_HBBS_PROXY_ADDR` | `--hbbs-proxy-addr` | `""` | 可选，保留外部开源 `hbbs` 时的 TCP `KeyExchange` 透明握手代理监听地址（与内置信令引擎互斥；留空关闭） |
| `RUSTDESK_HBBS_UPSTREAM` | `--hbbs-upstream` | `""` | 开启代理时上游开源 `hbbs` 的 TCP 地址（如 `hbbs:21116` 或 `192.168.1.10:21116`） |
| `RUSTDESK_HBBS_KEY_FILE` | `--hbbs-key-file` | `""` | 开启代理时 `hbbs` 的 Ed25519 私钥路径或目录（如 `/hbbs/id_ed25519` 或 `/hbbs`）；若 `RUSTDESK_KEY` 留空将自动派生公钥 |
| `RUSTDESK_HBBS_PROXY_UDP` | `--hbbs-proxy-udp` | `false` | 开启代理时是否同步在同端口透明代理 UDP 注册/心跳（用于不改路由器端口映射直接接管 `21116/tcp+udp`；跨公网连接将平滑回退到自建 `hbbr` 中继或 WebRTC） |
| `RUSTDESK_WEB_REMOTE_ENABLED` | `--web-remote-enabled` | `true` | 是否启用浏览器内置 Web 远程控制（`true` / `false`；复用 `21114` 端口，无需额外暴露端口） |
| `RUSTDESK_WEB_REMOTE_MAX_SESSIONS` | `--web-remote-max-sessions` | `32` | 允许的最大并发 Web 远控会话数（最小 `1`，防止低配 NAS/VPS 资源过载） |
| `RUSTDESK_REMOTE_WATERMARK` | `--remote-watermark` | `false` | 是否全局强制为所有 Web 远控会话叠加防篡改操作者/IP/时间戳水印（`true` / `false`；设为 `false` 时仍可按设备群组或分享链接单独启用） |
| `RUSTDESK_HBBS_RELAY_UPSTREAM` | `--hbbs-relay-upstream` | `""` | 可选，Web 远控连入 `hbbr` 中继服务器的内网覆盖地址（如 `hbbr:21117` 或 `192.168.1.10:21117`）；解决容器内无 NAT 回环时无法直连公网中继域名的问题 |
| `RUSTDESK_MASTER_KEY` | `--master-key` | `""` | 可选，32 字节主密钥（64 位十六进制或 Base64）；启用后以 XSalsa20-Poly1305 对数据库内的 2FA、Webhook、OIDC 与地址簿密码实施静态信封加密 |
| `RUSTDESK_METRICS_TOKEN` | `--metrics-token` | `""` | 可选，Prometheus `/metrics` 抓取专用静态 Bearer 令牌（也可使用带 `metrics:read` 权限的 PAT） |
| `RUSTDESK_METRICS_PUBLIC` | `--metrics-public` | `false` | 是否开放 `/metrics` 无鉴权访问（仅在隔离内网监控环境启用） |
| `RUSTDESK_UPDATE_CHECK` | `--update-check` | `true` | 是否允许后端为管理员检测 GitHub Releases 新版本（纯内网/离线环境可设为 `false` 彻底关闭外联请求） |

### 日志与 Docker Compose 辅助环境变量

| 环境变量 | 适用范围 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `RUST_LOG` | 全局运行时 | `info` | 日志输出级别（`error` / `warn` / `info` / `debug` / `trace`） |
| `RUSTDESK_UID` / `RUSTDESK_GID` | Docker Compose | `10001` | 容器非 root 运行 UID / GID（TrueNAS SCALE 可设为 `568` 直接匹配 `apps` 用户） |
| `RUSTDESK_DATA_VOLUME` | Docker Compose（默认、内置全栈、Caddy） | `rustdeck_data` | 挂载到容器 `/data` 的命名卷或宿主机目录。自定义 UID/GID 时请指定该用户可写的目录。 |
| `RUSTDESK_API_HOST_PORT` | Docker Compose | `21114` | 宿主机对外映射的 API / Web 控制台端口 |
| `RUSTDESK_NAT_HOST_PORT` | Docker Compose (`builtin`) | `21115` | 内置全栈模式宿主机 NAT 测试与在线绿点端口 |
| `RUSTDESK_RENDEZVOUS_HOST_PORT` | Docker Compose (`builtin`) | `21116` | 内置全栈模式宿主机信令 TCP + UDP 端口 |
| `RUSTDESK_RELAY_HOST_PORT` | Docker Compose (`builtin`) | `21117` | 内置全栈模式宿主机中继 TCP 端口 |
| `POSTGRES_PASSWORD` | Docker Compose (`--profile postgres`) | *(无默认值)* | 内置 PostgreSQL 容器的 `rustdesk` 用户密码（必须显式配置强密码，兼容旧变量 `RUSTDESK_PG_PASS`） |
| `MYSQL_PASSWORD` | Docker Compose (`--profile mysql`) | *(无默认值)* | 内置 MySQL 容器的 `rustdesk` 用户密码（必须显式配置强密码，兼容旧变量 `RUSTDESK_MYSQL_PASS`） |
| `MYSQL_ROOT_PASSWORD` | Docker Compose (`--profile mysql`) | *(无默认值)* | 内置 MySQL 容器的 `root` 用户密码（必须显式配置强密码，兼容旧变量 `RUSTDESK_MYSQL_ROOT_PASS`） |

---

## 📁 项目目录结构

```text
rustdeck/
├── .github/
│   ├── workflows/
│   │   ├── ci.yml              # PR/Push 前端构建、Rust fmt/clippy/test、PostgreSQL 16 + MySQL 8.4 真库兼容、Playwright E2E 与 Docker 冒烟测试
│   │   ├── pages.yml           # 自动部署 docs/ 中英文 GitHub Pages 官网
│   │   ├── release.yml         # 打 v* 标签自动构建 5 平台单二进制 + SHA256SUMS 并发布 Release
│   │   └── docker.yml          # 多架构 (amd64/arm64) 原生构建并发布至 GHCR（纯文档变更自动跳过）
│   ├── ISSUE_TEMPLATE/         # Bug 反馈与功能建议表单模板
│   ├── PULL_REQUEST_TEMPLATE.md
│   └── dependabot.yml          # Cargo / npm / Docker / Actions 每月自动依赖更新
├── LICENSE                     # Apache License 2.0 完整开源协议文本
├── README.md                   # 中文项目说明与部署运维文档
├── README_EN.md                # 英文项目说明与部署运维文档
├── assets/
│   ├── logo.svg                # RustDeck 原创几何矢量标志
│   ├── banner.svg              # RustDeck 仓库头图横幅
│   ├── social-preview.svg      # Social Preview 矢量源文件 (1280×640)
│   └── social-preview.png      # GitHub Social Preview 预览图 (1280×640)
├── deploy/                     # TrueNAS SCALE / Caddy HTTPS / 1Panel 开箱即用编排模板
├── docs/                       # GitHub Pages 双语官网、真实高清截图与 HomeLab HTTPS 反代实战指南
├── Cargo.toml                  # Rust Crate 清单（包名与二进制名：rustdeck，协议：Apache-2.0）
├── src/
│   ├── main.rs                 # 启动入口（加载 .env、分派 CLI 子命令或启动服务与后台巡检）
│   ├── lib.rs                  # 应用装配入口 build_app()
│   ├── env_loader.rs           # 零依赖 .env 自动探测与解析器
│   ├── config.rs               # clap CLI 参数与全量环境变量定义（含内置信令与内置中继配置）
│   ├── events.rs               # RBAC 安全的控制台 SSE 广播总线
│   ├── cli.rs                  # CLI 运维子命令（init-admin / reset-password / reset-2fa / encrypt-secrets / migrate-data / healthcheck）
│   ├── hbbs_proxy.rs           # 纯 Rust KeyExchange（v0/v1）双向加密流原语与外挂 hbbs 透明代理
│   ├── rendezvous/             # 净室 Apache-2.0 内置信令引擎（线缆编解码、Ed25519 密钥、ACL/只读权限注入、粘性路由、21115/21116 服务）
│   ├── relay/                  # 净室 Apache-2.0 内置轻量中继引擎（21117/tcp 配对转发、字节指标、活跃流踢断）
│   ├── remote/                 # 净室 Apache-2.0 Web 远控 & 远程终端后端引擎（Protobuf 编解码、NaCl E2EE、PTY 桥接与会话限流）
│   ├── wol.rs                  # 纯 Rust Wake-on-LAN MAC 校验与 Magic Packet 发送
│   ├── notify.rs               # 异步 6 渠道 Webhook 通知派发器
│   ├── background.rs           # 后台定时任务（过期记录清理 + 重点设备离线/恢复巡检）
│   ├── totp.rs                 # RFC 6238 TOTP 校验、otpauth:// URI 与 8 组恢复码
│   ├── error.rs                # 统一 AppError / AppResult 与 HTTP 错误响应
│   ├── store/                  # SeaORM 多数据库存储层（SQLite / PostgreSQL / MySQL）
│   │   ├── mod.rs              # 连接池管理、URL 规范化与自动迁移
│   │   ├── entities/           # 20 张核心数据表实体定义（含 rendezvous_peers、relay_nodes 等）
│   │   ├── migration/          # 跨方言 Schema 迁移（v1–v7）与旧版 SQLite 无损升级
│   │   ├── users.rs            # 用户管理与 bcrypt 鉴权
│   │   ├── sessions.rs         # Token 会话签发与多终端吊销
│   │   ├── two_fa.rs           # TOTP 密钥绑定、挑战令牌与恢复码管理
│   │   ├── devices/            # 设备管理、WOL/关注、UUID 防篡改与心跳同步
│   │   ├── groups.rs           # 设备群组与跨用户授权
│   │   ├── live_conns.rs       # 活跃远控连接内存态与远程断开指令队列
│   │   ├── addressbook/        # 地址簿（个人/共享、设备条目与 ARGB 标签）
│   │   ├── strategies.rs       # Strategy 策略模板、绑定优先级与受保护项过滤
│   │   ├── webhooks.rs         # Webhook 渠道配置存储
│   │   ├── backup.rs           # JSON 逻辑备份导出/幂等导入与过期清理
│   │   └── audit.rs            # 审计写入、备注更新与分页检索
│   └── api/                    # Axum HTTP 路由与协议处理层
│       ├── mod.rs              # 路由装配、安全响应头、可信代理 IP、限流、CORS 与 SPA 托管
│       ├── auth.rs             # 原生登录、2FA 两步验证、currentUser 与登出
│       ├── device.rs           # sysinfo、heartbeat（策略下发 + 活跃踢出）与审计上报
│       ├── group.rs            # 可访问群组、用户与分页设备查询
│       ├── ab.rs               # 地址簿 v2 与旧版 v1 兼容协议
│       └── console/            # Web 控制台全量 API（overview/devices/addressbook/groups/users/security/strategies/webhooks/backup/audits）
├── web/                        # React 19 + TypeScript + Vite + Tailwind CSS v4 控制台前端
│   ├── index.html              # 含无闪烁主题初始化脚本与内联 RustDeck SVG Favicon
│   ├── vite.config.ts          # 开发代理配置（/api、/healthz -> 127.0.0.1:21114）
│   ├── e2e/                    # Playwright 浏览器端到端冒烟测试套件
│   └── src/
│       ├── api/                # 强类型 REST API 与 SSE 事件流封装
│       ├── components/         # RustDeckLogo、ThemeProvider、CommandPalette、Modal 等组件
│       ├── i18n/               # 强类型多语言词典（简体中文 / English）与语言切换上下文
│       ├── pages/              # 10 个控制台业务页面 + FirstRunSetupPage / LoginPage / GuestSharePage + 懒加载 RemoteSessionPage & TerminalSessionPage
│       ├── remote/             # 双轨浏览器硬件解码器（WebCodecs / Live WebM MSE）与键鼠/IME 输入映射器
│       └── utils/              # 格式化、安全 SVG 渲染与 24 项策略元数据
├── tests/                      # 按领域拆分的 11 套完整集成测试（含端到端内置信令/ACL/中继、Web 远控、SSE/终端 RBAC 与 PostgreSQL/MySQL 多库兼容验证）
├── Dockerfile                  # 三阶段生产镜像构建（Node 22 -> Rust -> Debian 精简运行）
├── docker-compose.yml          # Standalone / full / postgres / mysql 编排模板
├── docker-compose.builtin.yml  # 单容器内置全栈（API + 内置信令 + 内置中继）Docker Compose Overlay
└── .env.example                # 环境变量配置示例
```

---

## 📄 开源协议

本项目基于 **[Apache License, Version 2.0](./LICENSE)** 协议开源。

```text
Copyright 2026 RustDeck Contributors

Licensed under the Apache License, Version 2.0 (the "License");
you may not use this file except in compliance with the License.
You may obtain a copy of the License at

    http://www.apache.org/licenses/LICENSE-2.0
```

你可以自由使用、修改、分发或将本项目用于商业与非商业自托管场景，只需遵循 Apache-2.0 协议要求保留版权声明与协议文本。完整条款请参阅 [LICENSE](./LICENSE)。

如遇使用问题或有功能建议，欢迎在 [GitHub Issues](https://github.com/DarrenLuo/rustdeck/issues) 反馈交流，也欢迎提交 Pull Request 共建 **RustDeck**。
