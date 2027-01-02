/* ==========================================================================
   RustDeck 2.5D Scroll-Driven Cinema Engine
   Reversible scroll state p in [0..1] · 3-plane parallax · Physical wipes
   Live optical signal canvases · Native <dialog> modals · Deterministic QA
   ========================================================================== */

(function () {
  "use strict";

  const LANG_KEY = "rustdeck_pages_lang";
  const params = new URLSearchParams(window.location.search);
  const QA_SCREENSHOT = params.get("screenshot") === "1";
  const QA_P = params.has("p") ? Number(params.get("p")) : null;
  const REDUCED_MOTION =
    params.get("reducedMotion") === "1" ||
    (window.matchMedia &&
      window.matchMedia("(prefers-reduced-motion: reduce)").matches);
  const FINE_POINTER =
    !REDUCED_MOTION &&
    !QA_SCREENSHOT &&
    window.matchMedia &&
    window.matchMedia("(pointer: fine)").matches;

  const CHAPTER_STOPS = [0.0, 0.28, 0.5, 0.7, 0.96];

  const I18N = {
    "zh-CN": {
      "meta.title": "RustDeck: 单二进制开源 RustDesk 控制平面",
      "nav.screens": "实景预览",
      "nav.deploy": "一分钟部署",
      "s2.title": "内置净室信令，\n复用密钥零重配",
      "s2.body":
        "单二进制直接接管 21115 与 21116 端口，完整实现 KeyExchange 加密握手、真源 IP 打洞与三级零信任 ACL。拷贝原有 hbbs 密钥即可接管全部在网客户端，无需逐台重配。",
      "s2.spec": "21115 / 21116 · KeyExchange · Zero-Trust ACL",
      "s3.title": "打开浏览器，直连全平台远程桌面",
      "s3.body":
        "复用 21114 端口与未修改官方客户端建立零转码 E2EE 桥接，自动启用 WebCodecs GPU 或 Live WebM MSE 双轨解码，并内置原生浏览器终端与限时访客分享。",
      "s3.cardCaption": "真实嵌入式 Web 控制台，零外部 CDN 依赖",
      "s3.cardAction": "查看全部 4 张实景 →",
      "s4.title": "跨区中继调度，\n企业治理一步到位",
      "s4.body":
        "支持多 hbbr 节点池 30 秒 RTT 探活、Split-Horizon 内外网分流与内置 21117 中继；配套 OIDC 单点登录、RFC 6238 2FA、地址簿共享、24 项心跳策略与 6 渠道告警。",
      "s4.spec": "Split-Horizon CIDR · OIDC PKCE · 24 Policies",
      "s5.title": "一分钟掌控你的\n私有远程控制平面",
      "s5.body":
        "Apache-2.0 开源、零订阅费、单二进制覆盖 amd64 与 arm64，支持 SQLite、PostgreSQL 与 MySQL 平滑迁移。",
      "s5.ctaDeploy": "获取一分钟部署命令",
      "s5.ctaGithub": "前往 GitHub 仓库",
      "s5.linkScreens": "控制台双主题实景",
      "s5.linkCompare": "hbbs/hbbr 能力对比",
      "s5.linkFaq": "常见问题与合规声明",
      "s5.linkReleases": "预编译二进制下载",
      "dlg.deployTitle": "一分钟部署 RustDeck",
      "dlg.screensTitle": "嵌入式 Web 控制台真实运行界面",
      "dlg.compareTitle": "与基础开源 hbbs / hbbr 能力边界对比",
      "dlg.faqTitle": "常见问题与独立项目声明",
      "deploy.tabAllInOne": "单容器全栈",
      "deploy.tabStandalone": "仅控制平面",
      "deploy.tabTruenas": "TrueNAS / 非 root",
      "deploy.truenasEnv": "# 在 .env 中设置以下三项，将 <pool> 换成实际存储池名",
      "deploy.truenasStart": "# 先创建 RustDeck 专用数据集，将 <pool> 换成与 .env 相同的存储池名",
      "deploy.tabBinary": "预编译单二进制",
      "deploy.setupTip":
        "启动后打开控制台「客户端接入」页面，可一键生成跨平台静默装机脚本、配置串与离线高对比度 SVG 二维码。",
      "deploy.linkHttps": "HomeLab HTTPS 反代实战指南 →",
      "deploy.linkTemplates": "TrueNAS / Caddy / 1Panel 模板 →",
      "screens.tabDashDark": "总览深色",
      "screens.tabDashLight": "总览浅色",
      "screens.tabDevices": "设备机群",
      "screens.tabSetup": "客户端接入",
      "screens.capDashDark":
        "总览仪表盘深色主题：一体式遥测指标带、活跃远控会话强踢、实时 SSE 同步状态与更新检测。",
      "screens.capDashLight":
        "总览仪表盘浅色主题：冷建筑银纸高对比界面，支持浅色、深色与跟随系统三态切换。",
      "screens.capDevices":
        "设备机群管理：在线优先稳定排序、Web 远控与远程终端快捷入口、批量运维与 WOL 唤醒。",
      "screens.capSetup":
        "客户端接入向导：一键生成跨平台静默装机脚本、配置串与离线高对比度 SVG 二维码。",
      "compare.colCap": "能力维度",
      "compare.colBase": "仅开源 hbbs / hbbr",
      "compare.colRustdeck": "RustDeck (Apache-2.0)",
      "compare.none": "不包含",
      "compare.r1Cap": "ID 注册、打洞与中继",
      "compare.r1Base": "原生支持（需分别维护）",
      "compare.r1Rd": "内置净室信令与中继 + 多 hbbr 节点池调度",
      "compare.r2Cap": "账号登录、2FA 与 SSO",
      "compare.r2Rd": "多用户、RFC 6238 TOTP 2FA、OIDC SSO、PAT",
      "compare.r3Cap": "跨机地址簿与团队群组",
      "compare.r3Rd": "地址簿 v2/v1 共享、彩色标签、三级群组角色",
      "compare.r4Cap": "免客户端浏览器远控",
      "compare.r4Rd": "WebCodecs GPU / Live WebM MSE + 浏览器终端",
      "compare.r5Cap": "策略管控、审计与告警",
      "compare.r5Rd": "24 项策略下发、会话强踢、6 渠道 Webhook、CSV",
      "compare.r6Cap": "开源协议与合规",
      "compare.r6Rd": "Apache License 2.0（100% 净室独立实现）",
      "faq.q1": "从现有开源 hbbs 迁移到 RustDeck 内置信令，客户端需要重配吗？",
      "faq.a1":
        "不需要。首次启动前，将旧 hbbs 的 id_ed25519 和 id_ed25519.pub 复制到命名卷 rustdeck_data 的根目录（容器内 /data）。自定义 UID/GID 时，请复制到 RUSTDESK_DATA_VOLUME 指定的宿主机目录，确保容器用户可读写。",
      "faq.q2": "内网只有 HTTP 时，浏览器 Web 远控能正常使用吗？",
      "faq.a2":
        "可以。HTTPS 与 localhost 下自动使用低延迟 WebCodecs GPU 解码；普通内网 HTTP 下会自动切换为纯前端 Live WebM MSE 解码通道。",
      "faq.q3": "后续设备增多，可以从默认 SQLite 迁移到 PostgreSQL 或 MySQL 吗？",
      "faq.a3":
        "完全支持。内置 rustdeck migrate-data 命令可将全部账号、设备、策略、地址簿与审计记录无损迁移至 PostgreSQL 或 MySQL。",
      "faq.q4": "RustDeck 与 RustDesk 官方团队是什么关系？",
      "faq.a4":
        "RustDeck 是以 Apache License 2.0 发布的独立第三方净室开源项目，与 RustDesk 官方团队及 Purslane Tech Pte. Ltd. 无隶属或赞助关系。",
      "footer.disclaimer":
        "独立项目与商标免责声明：RustDeck 是独立第三方开源项目，RustDesk 为 Purslane Tech Pte. Ltd. 注册商标。本项目全部服务端、信令/中继引擎与前端代码均为净室独立编写。",
      "common.copy": "复制",
      "common.copied": "已复制",
      "toast.copied": "命令已复制到剪贴板",
      "toast.copyFail": "复制失败，请手动选中复制",
    },
    en: {
      "meta.title": "RustDeck: Single-Binary RustDesk Control Plane",
      "nav.screens": "Live UI",
      "nav.deploy": "Deploy Now",
      "s2.title": "Built-in signaling, zero client reconfiguration",
      "s2.body":
        "One binary serves ports 21115 and 21116 directly with KeyExchange handshakes, true-IP hole punching, and 3-tier zero-trust ACLs. Drop in your existing hbbs key to migrate every online endpoint instantly.",
      "s2.spec": "21115 / 21116 · KeyExchange · Zero-Trust ACL",
      "s3.title": "Open a browser, reach every desktop",
      "s3.body":
        "Port 21114 bridges straight to unmodified official clients with zero-transcode E2EE, automatic WebCodecs GPU or Live WebM MSE decoding, a native browser terminal, and timed guest share links.",
      "s3.cardCaption": "Embedded zero-CDN console bundled directly in the binary",
      "s3.cardAction": "Explore all 4 live views →",
      "s4.title": "Multi-region relays with centralized governance",
      "s4.body":
        "Orchestrate external hbbr pools with 30-second RTT probes, Split-Horizon CIDR routing, or the built-in port 21117 relay alongside OIDC SSO, RFC 6238 2FA, shared address books, and 24 client policies.",
      "s4.spec": "Split-Horizon CIDR · OIDC PKCE · 24 Policies",
      "s5.title": "Own your private remote control plane in one minute",
      "s5.body":
        "Apache-2.0 open source, zero subscriptions, multi-arch amd64 and arm64 binaries, and lossless migration across SQLite, PostgreSQL, and MySQL.",
      "s5.ctaDeploy": "Get one-minute deploy commands",
      "s5.ctaGithub": "Open GitHub repository",
      "s5.linkScreens": "Live console screenshots",
      "s5.linkCompare": "Compare with hbbs / hbbr",
      "s5.linkFaq": "FAQ & license notice",
      "s5.linkReleases": "Prebuilt binaries",
      "dlg.deployTitle": "Deploy RustDeck in one minute",
      "dlg.screensTitle": "Authentic embedded Web Console screenshots",
      "dlg.compareTitle": "RustDeck vs. standalone hbbs / hbbr",
      "dlg.faqTitle": "FAQ & independent project notice",
      "deploy.tabAllInOne": "All-in-One Container",
      "deploy.tabStandalone": "Control Plane Only",
      "deploy.tabTruenas": "TrueNAS / Non-Root",
      "deploy.truenasEnv": "# Set these in .env and replace <pool> with your pool name",
      "deploy.truenasStart": "# Create a dedicated RustDeck dataset first. Replace <pool> as in .env",
      "deploy.tabBinary": "Prebuilt Binary",
      "deploy.setupTip":
        "After startup, open Client Setup inside the console for silent Windows, macOS, and Linux scripts, config strings, and offline SVG QR codes.",
      "deploy.linkHttps": "HomeLab HTTPS Reverse Proxy Guide →",
      "deploy.linkTemplates": "TrueNAS / Caddy / 1Panel Templates →",
      "screens.tabDashDark": "Dashboard Dark",
      "screens.tabDashLight": "Dashboard Light",
      "screens.tabDevices": "Fleet Devices",
      "screens.tabSetup": "Client Setup",
      "screens.capDashDark":
        "Dark overview: unified telemetry strip, active session kick controls, live SSE sync status, and release checks.",
      "screens.capDashLight":
        "Light overview: architectural silver paper palette with Light, Dark, and System theme modes.",
      "screens.capDevices":
        "Fleet management: deterministic online-first sorting, browser Web Remote and Terminal shortcuts, batch ops, and WOL.",
      "screens.capSetup":
        "Client setup wizard: one-click config strings, silent cross-platform provisioning scripts, and offline SVG QR codes.",
      "compare.colCap": "Capability",
      "compare.colBase": "Standalone hbbs / hbbr",
      "compare.colRustdeck": "RustDeck (Apache-2.0)",
      "compare.none": "Not included",
      "compare.r1Cap": "ID registry, punching, and relay",
      "compare.r1Base": "Included (separate binaries)",
      "compare.r1Rd": "Built-in clean-room signaling/relay + multi-hbbr pools",
      "compare.r2Cap": "Accounts, 2FA, and SSO",
      "compare.r2Rd": "Multi-user auth, RFC 6238 TOTP 2FA, OIDC SSO, PATs",
      "compare.r3Cap": "Address books and groups",
      "compare.r3Rd": "Address Book v2/v1 sharing, color tags, 3-tier roles",
      "compare.r4Cap": "Clientless browser remote",
      "compare.r4Rd": "WebCodecs GPU / Live WebM MSE + browser terminal",
      "compare.r5Cap": "Policies, audits, and alerts",
      "compare.r5Rd": "24 policies, live kick, 6 webhook channels, CSV export",
      "compare.r6Cap": "Open-source license",
      "compare.r6Rd": "Apache License 2.0 (100% clean-room implementation)",
      "faq.q1": "Do existing clients need reconfiguration when migrating from hbbs?",
      "faq.a1":
        "No. Before the first start, copy id_ed25519 and id_ed25519.pub from hbbs to the root of the rustdeck_data volume (/data in the container). For a custom UID/GID, copy them to the host directory set by RUSTDESK_DATA_VOLUME and give the container user read and write access.",
      "faq.q2": "Does Browser Web Remote work on plain LAN HTTP without HTTPS?",
      "faq.a2":
        "Yes. HTTPS and localhost use low-latency WebCodecs GPU decoding, while plain HTTP automatically falls back to a client-side Live WebM MSE pipeline.",
      "faq.q3": "Can I migrate from SQLite to PostgreSQL or MySQL later?",
      "faq.a3":
        "Yes. Run rustdeck migrate-data to copy every user, device, policy, address book, and audit record losslessly to PostgreSQL or MySQL.",
      "faq.q4": "Is RustDeck affiliated with the official RustDesk team?",
      "faq.a4":
        "No. RustDeck is an independent third-party Apache-2.0 clean-room project with no affiliation or endorsement from Purslane Tech Pte. Ltd.",
      "footer.disclaimer":
        "Independent project notice: RustDeck is an independent Apache-2.0 open-source project. RustDesk is a registered trademark of Purslane Tech Pte. Ltd. All server, signaling/relay, and web code is clean-room implemented.",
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

  function clamp(v, lo, hi) {
    return v < lo ? lo : v > hi ? hi : v;
  }

  function invLerp(a, b, v) {
    if (b === a) return 0;
    return clamp((v - a) / (b - a), 0, 1);
  }

  function easeOutCubic(x) {
    const k = 1 - clamp(x, 0, 1);
    return 1 - k * k * k;
  }

  function easeInOutCubic(x) {
    const c = clamp(x, 0, 1);
    return c < 0.5 ? 4 * c * c * c : 1 - Math.pow(-2 * c + 2, 3) / 2;
  }

  /* ---------- DOM References ---------- */
  const loaderEl = document.getElementById("stage-loader");
  const headerEl = document.getElementById("corner-header");
  const railEl = document.getElementById("chapter-rail");
  const railDots = Array.from(document.querySelectorAll(".rail-dot"));

  const sceneEls = [
    document.getElementById("scene-1"),
    document.getElementById("scene-2"),
    document.getElementById("scene-3"),
    document.getElementById("scene-4"),
    document.getElementById("scene-5"),
  ];

  const s1Scene = document.getElementById("s1-scene");
  const s1TitleWrap = document.getElementById("s1-title-wrap");
  const s1Mid = document.getElementById("s1-mid");

  const s2Scene = document.getElementById("s2-scene");
  const s2Near = document.getElementById("s2-near");
  const copyS2 = document.getElementById("copy-s2");

  const s3Scene = document.getElementById("s3-scene");
  const copyS3 = document.getElementById("copy-s3");
  const s3ConsoleWrap = document.getElementById("s3-console-wrap");
  const s3ConsoleCard = document.getElementById("s3-console-card");

  const s4Scene = document.getElementById("s4-scene");
  const s4Near = document.getElementById("s4-near");
  const copyS4 = document.getElementById("copy-s4");

  const s5Scene = document.getElementById("s5-scene");
  const copyS5 = document.getElementById("copy-s5");

  const wipePillar = document.getElementById("wipe-pillar");
  const wipeBeam = document.getElementById("wipe-beam");
  const doorLeft = document.getElementById("vault-door-left");
  const doorRight = document.getElementById("vault-door-right");

  const s1Canvas = document.getElementById("s1-canvas");
  const s2Canvas = document.getElementById("s2-canvas");
  const s4Canvas = document.getElementById("s4-canvas");

  /* ---------- Smooth Scroll & Fine-Pointer Parallax State ---------- */
  let targetP = QA_P !== null && Number.isFinite(QA_P) ? clamp(QA_P, 0, 1) : 0;
  let currentP = targetP;
  let pointerTargetX = 0;
  let pointerTargetY = 0;
  let pointerX = 0;
  let pointerY = 0;
  let activeSceneIdx = 0;

  function readScrollP() {
    if (QA_P !== null && Number.isFinite(QA_P)) return clamp(QA_P, 0, 1);
    const maxScroll = Math.max(
      1,
      document.documentElement.scrollHeight - window.innerHeight
    );
    return clamp(window.scrollY / maxScroll, 0, 1);
  }

  function jumpToP(p) {
    const maxScroll = Math.max(
      1,
      document.documentElement.scrollHeight - window.innerHeight
    );
    window.scrollTo({
      top: Math.round(clamp(p, 0, 1) * maxScroll),
      behavior: REDUCED_MOTION ? "auto" : "smooth",
    });
  }

  function setSceneActive(el, active, interactive) {
    if (!el) return;
    el.classList.toggle("is-active", active);
    el.classList.toggle("is-interactive", Boolean(active && interactive));
    if (!active) {
      el.style.clipPath = "";
      el.style.willChange = "auto";
    }
  }

  /* ---------- Pure Reversible Frame Renderer (Function of p, px, py) ---------- */
  function renderFrame(p, px, py) {
    const mx = REDUCED_MOTION ? 0 : px;
    const my = REDUCED_MOTION ? 0 : py;

    // Corner header & rail: strictly hidden & inert at p = 0, revealed once scroll starts
    const chromeVisible = p > 0.032;
    if (headerEl) {
      headerEl.classList.toggle("is-visible", chromeVisible);
      headerEl.inert = !chromeVisible;
    }
    if (railEl) {
      railEl.classList.toggle("is-visible", chromeVisible);
      railEl.inert = !chromeVisible;
    }

    // Active chapter index for progress rail
    let chapterIdx = 0;
    if (p >= 0.81) chapterIdx = 4;
    else if (p >= 0.6) chapterIdx = 3;
    else if (p >= 0.4) chapterIdx = 2;
    else if (p >= 0.18) chapterIdx = 1;
    activeSceneIdx = chapterIdx;
    railDots.forEach(function (dot, i) {
      if (i === chapterIdx) dot.setAttribute("aria-current", "true");
      else dot.removeAttribute("aria-current");
    });

    /* ----- SCENE 1: Cover (0.00 -> 0.21) + Zoom-Through Iris into Scene 2 (0.15 -> 0.21) ----- */
    const s1On = p <= 0.215;
    setSceneActive(sceneEls[0], s1On, p < 0.16);
    if (s1On) {
      const local = invLerp(0.0, 0.15, p);
      const exitT = invLerp(0.15, 0.21, p);
      const vaultScale = 1.07 + local * 0.09 + exitT * 0.14;
      s1Scene.style.transform = `translate3d(${(-mx * 10).toFixed(2)}px, ${(-my * 7 - local * 10).toFixed(2)}px, 0) scale(${vaultScale.toFixed(4)})`;

      // Giant title sandwiched behind monolith: drifts upward & fades smoothly as zoom engages
      const titleY = -local * 36 - exitT * 52;
      const titleScale = 1.0 + local * 0.05;
      const titleOpacity = 1 - easeInOutCubic(invLerp(0.09, 0.17, p));
      s1TitleWrap.style.transform = `translate3d(${(mx * 5).toFixed(2)}px, ${(titleY + my * 4).toFixed(2)}px, 0) scale(${titleScale.toFixed(4)})`;
      s1TitleWrap.style.opacity = titleOpacity.toFixed(3);

      // Foreground monolith (bottom-anchored): rises & pushes past camera lens with optional optical defocus
      const monoScale = 1.04 + local * 0.26 + easeInOutCubic(exitT) * 1.45;
      const monoY = local * 28 + easeInOutCubic(exitT) * 180;
      const monoOpacity = 1 - invLerp(0.185, 0.21, p);
      s1Mid.style.transform = `translate3d(${(mx * 20).toFixed(2)}px, ${(monoY + my * 10).toFixed(2)}px, 0) scale(${monoScale.toFixed(4)})`;
      s1Mid.style.opacity = monoOpacity.toFixed(3);
      if (!REDUCED_MOTION && exitT > 0.05) {
        s1Mid.style.filter = `blur(${(exitT * 6).toFixed(2)}px)`;
      } else {
        s1Mid.style.filter = "none";
      }
    } else {
      s1Mid.style.filter = "none";
    }

    /* ----- SCENE 2: Signaling Corridor (0.15 -> 0.435) ----- */
    const s2On = p >= 0.15 && p <= 0.435;
    setSceneActive(sceneEls[1], s2On, p >= 0.2 && p <= 0.375);
    if (s2On) {
      // Strictly iris-clipped out of the monolith's vertical glowing copper core seam
      if (p < 0.21) {
        const irisT = easeInOutCubic(invLerp(0.15, 0.21, p));
        const insetX = (50 * (1 - irisT)).toFixed(3);
        sceneEls[1].style.clipPath = `inset(0% ${insetX}% 0% ${insetX}%)`;
      } else {
        sceneEls[1].style.clipPath = "none";
      }

      const local = invLerp(0.18, 0.41, p);
      const s2Scale = 1.12 + local * 0.07;
      const s2PanX = -1.8 + local * 3.2; // subtle rightward drift within overscan
      s2Scene.style.transform = `translate3d(calc(${s2PanX.toFixed(2)}% + ${(-mx * 10).toFixed(2)}px), ${(-my * 7).toFixed(2)}px, 0) scale(${s2Scale.toFixed(4)})`;

      // Right-anchored near-lens rack rail: pre-scaled 1.12, clamped so right border NEVER pulls onscreen
      const nearX = clamp(1.2 + (1 - local) * 3.8 + mx * 1.4, 0, 14);
      const nearY = (-local * 18 + my * 10).toFixed(2);
      s2Near.style.transform = `translate3d(${nearX.toFixed(2)}%, ${nearY}px, 0) scale(1.12)`;

      const cIn = easeOutCubic(invLerp(0.19, 0.245, p));
      const cOut = 1 - easeInOutCubic(invLerp(0.355, 0.385, p));
      const cOp = cIn * cOut;
      const cShift = (1 - cIn) * 24 - (1 - cOut) * 18;
      copyS2.style.opacity = cOp.toFixed(3);
      copyS2.style.setProperty("--copy-y", `${cShift.toFixed(1)}px`);
    }

    /* ----- TRANSITION 2 -> 3: Solid Steel Pillar Lateral Wipe (0.37 -> 0.43) ----- */
    const t23On = p >= 0.37 && p <= 0.43;
    if (t23On) {
      const t = easeInOutCubic(invLerp(0.37, 0.43, p));
      // Sweep pillar one-way right (104vw) -> left (-38vw); opaque spine at left + 17vw
      const pillarLeft = 104 - t * 142;
      const spineX = clamp(pillarLeft + 17, 0, 100);
      wipePillar.style.visibility = "visible";
      wipePillar.style.transform = `translate3d(${pillarLeft.toFixed(3)}vw, 0, 0)`;

      setSceneActive(sceneEls[2], true, false);
      sceneEls[2].style.clipPath = `inset(0% 0% 0% ${spineX.toFixed(3)}%)`;
    } else {
      wipePillar.style.visibility = "hidden";
    }

    /* ----- SCENE 3: Clientless WebGPU Remote (0.37 -> 0.635) ----- */
    const s3On = p >= 0.37 && p <= 0.635;
    if (s3On) {
      if (!t23On) {
        setSceneActive(sceneEls[2], true, p >= 0.425 && p <= 0.575);
        sceneEls[2].style.clipPath = "none";
      }
      const local = invLerp(0.41, 0.61, p);
      const s3Scale = 1.07 + local * 0.08;
      s3Scene.style.transform = `translate3d(${(-mx * 9).toFixed(2)}px, ${(-my * 6 - local * 10).toFixed(2)}px, 0) scale(${s3Scale.toFixed(4)})`;

      const cIn = easeOutCubic(invLerp(0.415, 0.465, p));
      const cOut = 1 - easeInOutCubic(invLerp(0.555, 0.585, p));
      const cOp = cIn * cOut;
      copyS3.style.opacity = cOp.toFixed(3);
      copyS3.style.setProperty("--copy-y", `${((1 - cIn) * 20).toFixed(1)}px`);

      // Floating 3D perspective real Console card hovering cleanly over the desk
      const cardIn = easeOutCubic(invLerp(0.41, 0.47, p));
      const cardOut = 1 - easeInOutCubic(invLerp(0.56, 0.59, p));
      const cardOp = cardIn * cardOut;
      const cardY = (1 - cardIn) * 34 - local * 10;
      const tiltY = mx * 5.5;
      const tiltX = -my * 3.5 + (1 - cardIn) * 6;
      s3ConsoleWrap.style.opacity = cardOp.toFixed(3);
      s3ConsoleWrap.style.pointerEvents = cardOp > 0.5 ? "auto" : "none";
      s3ConsoleCard.style.transform = `translate3d(0, ${cardY.toFixed(1)}px, 0) rotateX(${tiltX.toFixed(2)}deg) rotateY(${tiltY.toFixed(2)}deg)`;
    } else {
      setSceneActive(sceneEls[2], false, false);
    }

    /* ----- TRANSITION 3 -> 4: Solid Horizontal Steel Beam Vertical Lift (0.57 -> 0.63) ----- */
    const t34On = p >= 0.57 && p <= 0.63;
    if (t34On) {
      const t = easeInOutCubic(invLerp(0.57, 0.63, p));
      // Sweep beam bottom (104dvh) -> top (-34dvh); opaque spine at top + 15dvh
      const beamTop = 104 - t * 138;
      const bandY = clamp(beamTop + 15, 0, 100);
      wipeBeam.style.visibility = "visible";
      wipeBeam.style.transform = `translate3d(0, ${beamTop.toFixed(3)}dvh, 0)`;

      setSceneActive(sceneEls[3], true, false);
      sceneEls[3].style.clipPath = `inset(${bandY.toFixed(3)}% 0% 0% 0%)`;
    } else {
      wipeBeam.style.visibility = "hidden";
    }

    /* ----- SCENE 4: Global Multi-Relay Tower (0.57 -> 0.808) ----- */
    const s4On = p >= 0.57 && p < 0.808;
    if (s4On) {
      if (!t34On) {
        setSceneActive(sceneEls[3], true, p >= 0.625 && p <= 0.775);
        sceneEls[3].style.clipPath = "none";
      }
      const local = invLerp(0.61, 0.79, p);
      const s4Scale = 1.11 + local * 0.07;
      const s4PanX = 1.5 - local * 2.8;
      s4Scene.style.transform = `translate3d(calc(${s4PanX.toFixed(2)}% + ${(-mx * 10).toFixed(2)}px), ${(-my * 7).toFixed(2)}px, 0) scale(${s4Scale.toFixed(4)})`;

      // Left-anchored gantry beam: pre-scaled 1.12, clamped outward (<= 0%) so left border never shows
      const nearX = clamp(-1.2 - local * 4.2 + mx * 1.4, -14, 0);
      const nearY = (-local * 16 + my * 10).toFixed(2);
      s4Near.style.transform = `translate3d(${nearX.toFixed(2)}%, ${nearY}px, 0) scale(1.12)`;

      const cIn = easeOutCubic(invLerp(0.615, 0.665, p));
      const cOut = 1 - easeInOutCubic(invLerp(0.755, 0.785, p));
      const cOp = cIn * cOut;
      const cShift = (1 - cIn) * 24 - (1 - cOut) * 18;
      copyS4.style.opacity = cOp.toFixed(3);
      copyS4.style.setProperty("--copy-y", `${cShift.toFixed(1)}px`);
    } else {
      setSceneActive(sceneEls[3], false, false);
    }

    /* ----- TRANSITION 4 -> 5: Symmetrical Anodized Vault Doors (0.77 -> 0.85) ----- */
    const t45On = p >= 0.77 && p <= 0.855;
    if (t45On) {
      let doorProgress = 0; // 0 = wide open offscreen, 1 = sealed shut at center
      if (p < 0.805) {
        doorProgress = easeInOutCubic(invLerp(0.77, 0.805, p));
      } else if (p <= 0.815) {
        doorProgress = 1;
      } else {
        doorProgress = 1 - easeInOutCubic(invLerp(0.815, 0.855, p));
      }
      const leftOffset = -(1 - doorProgress) * 56;
      const rightOffset = (1 - doorProgress) * 56;
      doorLeft.style.visibility = "visible";
      doorRight.style.visibility = "visible";
      doorLeft.style.transform = `translate3d(${leftOffset.toFixed(3)}vw, 0, 0)`;
      doorRight.style.transform = `translate3d(${rightOffset.toFixed(3)}vw, 0, 0)`;
    } else {
      doorLeft.style.visibility = "hidden";
      doorRight.style.visibility = "hidden";
    }

    /* ----- SCENE 5: Closing Sanctuary Finale (swapped cleanly behind sealed doors at p >= 0.808) ----- */
    const s5On = p >= 0.808;
    setSceneActive(sceneEls[4], s5On, p >= 0.83);
    if (s5On) {
      sceneEls[4].style.clipPath = "none";
      const local = invLerp(0.82, 1.0, p);
      const s5Scale = 1.12 - local * 0.05; // graceful pull-back revealing full symmetrical sanctuary
      s5Scene.style.transform = `translate3d(${(-mx * 8).toFixed(2)}px, ${(-my * 5).toFixed(2)}px, 0) scale(${s5Scale.toFixed(4)})`;

      const cIn = easeOutCubic(invLerp(0.835, 0.895, p));
      copyS5.style.opacity = cIn.toFixed(3);
      copyS5.style.setProperty("--copy-y", `${((1 - cIn) * 20).toFixed(1)}px`);
    }
  }

  /* ---------- Subtle Live Optical Canvases (Disabled in Reduced Motion) ---------- */
  const s1Motes = Array.from({ length: 26 }, function (_, i) {
    return {
      x: ((i * 37) % 100) / 100,
      y: ((i * 53) % 100) / 100,
      r: 1 + (i % 3) * 0.7,
      vy: 0.008 + (i % 5) * 0.003,
      copper: i % 3 !== 0,
    };
  });

  function resizeCanvases() {
    [s1Canvas, s2Canvas, s4Canvas].forEach(function (cv) {
      if (!cv) return;
      const rect = cv.getBoundingClientRect();
      const dpr = Math.min(window.devicePixelRatio || 1, 2);
      const w = Math.max(1, Math.round(rect.width * dpr));
      const h = Math.max(1, Math.round(rect.height * dpr));
      if (cv.width !== w || cv.height !== h) {
        cv.width = w;
        cv.height = h;
      }
    });
  }

  function drawCanvases(nowSec) {
    if (REDUCED_MOTION) return;

    // Scene 1: subtle copper/teal vault ambient motes behind monolith
    if (sceneEls[0].classList.contains("is-active") && s1Canvas) {
      const ctx = s1Canvas.getContext("2d");
      const w = s1Canvas.width;
      const h = s1Canvas.height;
      ctx.clearRect(0, 0, w, h);
      for (let i = 0; i < s1Motes.length; i++) {
        const m = s1Motes[i];
        const py = ((m.y - nowSec * m.vy) % 1 + 1) % 1;
        const px = m.x + Math.sin(nowSec * 0.6 + i) * 0.006;
        const alpha = 0.12 + 0.16 * Math.sin(nowSec * 1.3 + i * 1.7);
        ctx.fillStyle = m.copper
          ? `rgba(234, 88, 12, ${alpha.toFixed(3)})`
          : `rgba(45, 212, 191, ${(alpha * 0.75).toFixed(3)})`;
        ctx.beginPath();
        ctx.arc(px * w, py * h, m.r * (w / 1280), 0, Math.PI * 2);
        ctx.fill();
      }
    }

    // Scene 2: optical packet pulses strictly across right-hand rack depth (x >= 55%)
    if (sceneEls[1].classList.contains("is-active") && s2Canvas) {
      const ctx = s2Canvas.getContext("2d");
      const w = s2Canvas.width;
      const h = s2Canvas.height;
      ctx.clearRect(0, 0, w, h);
      const lines = [
        { x0: 0.58, y0: 0.34, x1: 0.94, y1: 0.44, copper: true, speed: 0.42 },
        { x0: 0.6, y0: 0.56, x1: 0.93, y1: 0.52, copper: false, speed: 0.33 },
        { x0: 0.57, y0: 0.72, x1: 0.92, y1: 0.63, copper: true, speed: 0.29 },
      ];
      lines.forEach(function (ln, idx) {
        const t = (nowSec * ln.speed + idx * 0.37) % 1;
        const px = (ln.x0 + (ln.x1 - ln.x0) * t) * w;
        const py = (ln.y0 + (ln.y1 - ln.y0) * t) * h;
        const tailT = Math.max(0, t - 0.14);
        const tx = (ln.x0 + (ln.x1 - ln.x0) * tailT) * w;
        const ty = (ln.y0 + (ln.y1 - ln.y0) * tailT) * h;
        const grad = ctx.createLinearGradient(tx, ty, px, py);
        if (ln.copper) {
          grad.addColorStop(0, "rgba(234, 88, 12, 0)");
          grad.addColorStop(1, "rgba(255, 130, 72, 0.72)");
        } else {
          grad.addColorStop(0, "rgba(45, 212, 191, 0)");
          grad.addColorStop(1, "rgba(94, 234, 212, 0.68)");
        }
        ctx.strokeStyle = grad;
        ctx.lineWidth = Math.max(1.5, w / 900);
        ctx.beginPath();
        ctx.moveTo(tx, ty);
        ctx.lineTo(px, py);
        ctx.stroke();

        ctx.fillStyle = ln.copper ? "#ff9c6e" : "#5eead4";
        ctx.beginPath();
        ctx.arc(px, py, Math.max(2.2, w / 650), 0, Math.PI * 2);
        ctx.fill();
      });
    }

    // Scene 4: subtle telemetry arcs curving from relay tower beacon (left 40%) toward low horizon
    if (sceneEls[3].classList.contains("is-active") && s4Canvas) {
      const ctx = s4Canvas.getContext("2d");
      const w = s4Canvas.width;
      const h = s4Canvas.height;
      ctx.clearRect(0, 0, w, h);
      const arcs = [
        { sx: 0.27, sy: 0.18, cx: 0.45, cy: 0.08, ex: 0.62, ey: 0.88, copper: true, speed: 0.26 },
        { sx: 0.31, sy: 0.24, cx: 0.42, cy: 0.48, ex: 0.48, ey: 0.92, copper: false, speed: 0.32 },
      ];
      arcs.forEach(function (arc, idx) {
        ctx.save();
        ctx.setLineDash([4, 8]);
        ctx.strokeStyle = arc.copper
          ? "rgba(234, 88, 12, 0.18)"
          : "rgba(45, 212, 191, 0.16)";
        ctx.lineWidth = Math.max(1, w / 1400);
        ctx.beginPath();
        ctx.moveTo(arc.sx * w, arc.sy * h);
        ctx.quadraticCurveTo(arc.cx * w, arc.cy * h, arc.ex * w, arc.ey * h);
        ctx.stroke();
        ctx.restore();

        const u = (nowSec * arc.speed + idx * 0.45) % 1;
        const inv = 1 - u;
        const px =
          (inv * inv * arc.sx + 2 * inv * u * arc.cx + u * u * arc.ex) * w;
        const py =
          (inv * inv * arc.sy + 2 * inv * u * arc.cy + u * u * arc.ey) * h;
        ctx.fillStyle = arc.copper ? "#ff8248" : "#5eead4";
        ctx.beginPath();
        ctx.arc(px, py, Math.max(2.4, w / 620), 0, Math.PI * 2);
        ctx.fill();
      });
    }
  }

  /* ---------- Animation Loop ---------- */
  function tick(ts) {
    targetP = readScrollP();
    if (QA_SCREENSHOT || REDUCED_MOTION) {
      currentP = targetP;
      pointerX = 0;
      pointerY = 0;
    } else {
      currentP += (targetP - currentP) * 0.14;
      if (Math.abs(targetP - currentP) < 0.00015) currentP = targetP;
      pointerX += (pointerTargetX - pointerX) * 0.08;
      pointerY += (pointerTargetY - pointerY) * 0.08;
    }

    renderFrame(currentP, pointerX, pointerY);
    drawCanvases((ts || 0) * 0.001);

    if (!QA_SCREENSHOT) {
      window.requestAnimationFrame(tick);
    }
  }

  /* ---------- Language, Native <dialog> Modals, Tabs & Clipboard ---------- */
  let toastTimer = null;
  function showToast(msg) {
    const el = document.getElementById("toast");
    if (!el) return;
    el.textContent = msg;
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

    document.querySelectorAll("[data-i18n]").forEach(function (node) {
      const key = node.getAttribute("data-i18n");
      if (key && I18N[lang][key] !== undefined) {
        node.textContent = I18N[lang][key];
      }
    });

    const langLabel = document.getElementById("lang-label");
    if (langLabel) langLabel.textContent = lang === "zh-CN" ? "EN" : "中文";
    if (persist) {
      try {
        localStorage.setItem(LANG_KEY, lang);
      } catch (e) {}
    }
  }

  function initDialogs() {
    document.querySelectorAll("[data-open-dialog]").forEach(function (btn) {
      btn.addEventListener("click", function () {
        const id = btn.getAttribute("data-open-dialog");
        const dlg = id ? document.getElementById(id) : null;
        if (dlg && typeof dlg.showModal === "function" && !dlg.open) {
          dlg.showModal();
        }
      });
    });

    document.querySelectorAll("dialog.cinema-dialog").forEach(function (dlg) {
      dlg.querySelectorAll("[data-close-dialog]").forEach(function (btn) {
        btn.addEventListener("click", function () {
          dlg.close();
        });
      });
      dlg.addEventListener("click", function (e) {
        if (e.target === dlg) dlg.close();
      });
    });
  }

  function initDialogTabs() {
    document.querySelectorAll("[data-tabgroup]").forEach(function (tablist) {
      const tabs = Array.from(tablist.querySelectorAll('[role="tab"]'));
      function activate(tab, focusTab) {
        tabs.forEach(function (item) {
          const active = item === tab;
          item.setAttribute("aria-selected", active ? "true" : "false");
          item.setAttribute("tabindex", active ? "0" : "-1");
          const panelId = item.getAttribute("aria-controls");
          const panel = panelId ? document.getElementById(panelId) : null;
          if (panel) panel.hidden = !active;
        });
        if (focusTab) tab.focus();
      }
      tabs.forEach(function (tab, idx) {
        tab.addEventListener("click", function () {
          activate(tab, false);
        });
        tab.addEventListener("keydown", function (e) {
          if (e.key === "ArrowRight") {
            e.preventDefault();
            activate(tabs[(idx + 1) % tabs.length], true);
          } else if (e.key === "ArrowLeft") {
            e.preventDefault();
            activate(tabs[(idx - 1 + tabs.length) % tabs.length], true);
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
    document.querySelectorAll("[data-copy-target]").forEach(function (btn) {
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

  /* ---------- Deterministic QA Text Box Extractor ---------- */
  function collectQaTextBoxes() {
    const boxes = [];
    const candidates = document.querySelectorAll(
      ".corner-header.is-visible button, .scene.is-active h1, .scene.is-active h2, .scene.is-active p, .scene.is-active .copy-spec, .scene.is-active .btn-cinema-primary, .scene.is-active .btn-cinema-secondary, .scene.is-active .finale-link"
    );
    candidates.forEach(function (el) {
      const style = window.getComputedStyle(el);
      if (style.visibility === "hidden" || style.display === "none") return;
      if (parseFloat(style.opacity) < 0.35) return;
      let parent = el.parentElement;
      while (parent && parent !== document.body) {
        const ps = window.getComputedStyle(parent);
        if (ps.visibility === "hidden" || parseFloat(ps.opacity) < 0.35) return;
        parent = parent.parentElement;
      }
      const r = el.getBoundingClientRect();
      if (r.width < 8 || r.height < 8) return;
      if (r.bottom < 0 || r.top > window.innerHeight || r.right < 0 || r.left > window.innerWidth) {
        return;
      }
      boxes.push({
        label: (el.textContent || "").trim().slice(0, 36),
        color: style.color,
        fontSize: parseFloat(style.fontSize) || 16,
        fontWeight: parseInt(style.fontWeight, 10) || 400,
        isCoverTitle: el.getAttribute("data-qa-cover") === "true",
        x0: Math.max(0, Math.round(r.left)),
        y0: Math.max(0, Math.round(r.top)),
        x1: Math.min(window.innerWidth, Math.round(r.right)),
        y1: Math.min(window.innerHeight, Math.round(r.bottom)),
      });
    });
    window.__QA_TEXT_BOXES__ = boxes;
  }

  /* ---------- Boot Gating on Visible Images + Warm Offscreen Decode ---------- */
  function waitImageReady(img, timeoutMs) {
    if (!img) return Promise.resolve();
    if (img.complete && img.naturalWidth > 0) return Promise.resolve();
    return new Promise(function (resolve) {
      let done = false;
      function finish() {
        if (done) return;
        done = true;
        resolve();
      }
      img.addEventListener("load", finish, { once: true });
      img.addEventListener("error", finish, { once: true });
      window.setTimeout(finish, timeoutMs);
    });
  }

  function boot() {
    if (QA_SCREENSHOT) {
      document.body.classList.add("is-qa");
    }
    applyLanguage(currentLang, false);
    initDialogs();
    initDialogTabs();
    initCopyButtons();
    resizeCanvases();

    const langBtn = document.getElementById("lang-toggle");
    if (langBtn) {
      langBtn.addEventListener("click", function () {
        applyLanguage(currentLang === "zh-CN" ? "en" : "zh-CN", true);
      });
    }

    const backTop = document.getElementById("btn-back-top");
    if (backTop) {
      backTop.addEventListener("click", function () {
        jumpToP(0);
      });
    }

    railDots.forEach(function (dot) {
      dot.addEventListener("click", function () {
        jumpToP(Number(dot.getAttribute("data-jump") || "0"));
      });
    });

    if (FINE_POINTER) {
      window.addEventListener(
        "pointermove",
        function (e) {
          pointerTargetX = (e.clientX / Math.max(1, window.innerWidth) - 0.5) * 2;
          pointerTargetY = (e.clientY / Math.max(1, window.innerHeight) - 0.5) * 2;
        },
        { passive: true }
      );
    }

    window.addEventListener("resize", resizeCanvases, { passive: true });

    // Keyboard chapter navigation when no modal is open
    window.addEventListener("keydown", function (e) {
      if (document.querySelector("dialog[open]")) return;
      if (e.key === "ArrowDown" || e.key === "PageDown") {
        e.preventDefault();
        jumpToP(CHAPTER_STOPS[Math.min(CHAPTER_STOPS.length - 1, activeSceneIdx + 1)]);
      } else if (e.key === "ArrowUp" || e.key === "PageUp") {
        e.preventDefault();
        jumpToP(CHAPTER_STOPS[Math.max(0, activeSceneIdx - 1)]);
      }
    });

    // Render initial state immediately before boot loader fades
    renderFrame(currentP, 0, 0);

    const visibleImgs = Array.from(
      document.querySelectorAll(".scene.is-active img")
    );
    const gateImgs = visibleImgs.length > 0 ? visibleImgs : [s1Scene, s1Mid];
    const fontsReady =
      document.fonts && document.fonts.ready
        ? Promise.race([
            document.fonts.ready,
            new Promise(function (r) {
              window.setTimeout(r, 2500);
            }),
          ])
        : Promise.resolve();

    Promise.all([
      Promise.all(
        gateImgs.map(function (img) {
          return waitImageReady(img, 5000);
        })
      ),
      fontsReady,
    ]).then(function () {
      if (loaderEl) {
        if (QA_SCREENSHOT) {
          loaderEl.style.display = "none";
        } else {
          loaderEl.classList.add("is-ready");
        }
      }

      // Warm-decode offscreen 2.5D layers asynchronously after Beat 0 boots
      if (!QA_SCREENSHOT) {
        document.querySelectorAll(".scene img").forEach(function (img) {
          if (typeof img.decode === "function") {
            img.decode().catch(function () {});
          }
        });
        window.requestAnimationFrame(tick);
      } else {
        renderFrame(currentP, 0, 0);
        drawCanvases(1.2);
        window.requestAnimationFrame(function () {
          window.requestAnimationFrame(function () {
            collectQaTextBoxes();
            document.body.id = "screenshot-ready";
          });
        });
      }
    });
  }

  boot();
})();
