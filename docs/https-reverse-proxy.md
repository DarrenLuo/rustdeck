# HTTPS 反向代理与 HomeLab（无 80/443 端口）部署指南

为 RustDeck 的 `21114` 端口配置 **HTTPS** 后，浏览器将自动进入安全上下文（Secure Context），全面解锁以下进阶能力：

- **WebCodecs GPU 超低延迟硬件解码**（比内网 HTTP 兼容模式下的 MSE 延迟更低、帧率更稳）
- **远端 Opus 音频实时透传**
- **系统剪贴板一键读写 & 全屏系统快捷键锁定（Keyboard Lock）**
- **端到端加密的 Web 控制台与原生客户端 API 通信**

> [!IMPORTANT]
> **只有 `21114`（HTTP/WebSocket/SSE）走 HTTPS 反向代理！**
> 信令与中继端口（`21115/tcp`、`21116/tcp+udp`、`21117/tcp`）使用原生 RustDesk 加密二进制协议，**请直接由路由器端口转发或直连暴露，切勿放入 HTTP 反向代理**。

---

## 方案一：有公网 80 / 443 端口（推荐 Caddy 一键自动证书）

直接复用仓库内置模板 [docker-compose.caddy.yml](../deploy/docker-compose.caddy.yml) 与 [Caddyfile.example](../deploy/Caddyfile.example)：

```bash
cp deploy/Caddyfile.example deploy/Caddyfile
# 将 deploy/Caddyfile 内的 remote.example.com 替换为你的域名
docker compose -f deploy/docker-compose.caddy.yml up -d
```

Caddy 会自动申请并续期 Let's Encrypt 证书，原生支持 WebSocket（`/api/console/remote/ws`）与 SSE 实时推送（`/api/console/events`）。

---

## 方案二：家庭宽带无 80 / 443 端口（Nginx Proxy Manager Plus + Cloudflare DNS-01）

家用宽带通常封禁 80 与 443 端口，此时可通过 **DNS-01 验证** 在任意自定义 HTTPS 端口（例如 `8443` 或 `21443`）签发受信任的正式 HTTPS 证书。

### 1. 准备 Cloudflare API Token（常见避坑点）

1. 登录 Cloudflare 控制台 → **My Profile → API Tokens → Create Token**。
2. 选择模板 **Edit zone DNS**，权限为 `Zone : DNS : Edit`，资源范围选择你的域名（Zone Resources → Include → Specific zone）。
3. **关键格式提示**：在 Nginx Proxy Manager / NPM Plus 的 **Credentials File Content** 框中，**必须保留完整的变量名与等号格式**，不要只粘贴裸 Token（否则会报 `Error 6003 / 6111: Invalid format for Authorization header`）：

```ini
dns_cloudflare_api_token = YOUR_CLOUDFLARE_API_TOKEN_HERE
```

### 2. 在 Nginx Proxy Manager Plus 中创建反代主机

1. **SSL Certificates → Add SSL Certificate → Let's Encrypt**：
   - Domain Names 填写 `remote.example.com`（或泛域名 `*.example.com`）
   - 勾选 **Use a DNS Challenge** → DNS Provider 选择 **Cloudflare** → 填入上方 `dns_cloudflare_api_token = ...` 并保存。
2. **Hosts → Proxy Hosts → Add Proxy Host**：
   - **Domain Names**：`remote.example.com`
   - **Scheme**：`http`
   - **Forward Hostname / IP**：RustDeck 所在宿主机内网 IP 或容器名（如 `rustdeck`）
   - **Forward Port**：`21114`
   - **Websockets Support**：**必须开启**（否则 Web 远控与 Web 终端无法连接）
   - **SSL 标签页**：选择刚才签发的证书，开启 **Force SSL** 与 **HTTP/2 Support**。
3. **Advanced（自定义 Nginx 配置，保障 SSE 实时推送零缓冲）**：

```nginx
proxy_buffering off;
proxy_read_timeout 3600s;
proxy_send_timeout 3600s;
```

### 3. 开启 RustDeck 代理信任头

在 RustDeck 的 `.env` 或 Compose 环境变量中设置：

```env
RUSTDESK_TRUST_PROXY=true
```

这样 RustDeck 会准确记录反代透传的真实客户端公网 IP（用于审计日志与防爆破限流）。

### 4. 路由器端口转发清单

假设你把 NPM Plus 的 HTTPS 端口映射到外网 `8443`，路由器需放行：

| 外网端口 | 协议 | 转发目标 | 用途 |
| :--- | :--- | :--- | :--- |
| `8443`（自定义） | TCP | 反代服务器 `:443` | Web 控制台、Web 远控/终端、API（HTTPS） |
| `21115` | TCP | RustDeck `:21115` | NAT 探测与在线绿点 |
| `21116` | TCP + UDP | RustDeck `:21116` | 内置信令、加密握手与 P2P 打洞 |
| `21117` | TCP | RustDeck `:21117` | 内置中继转发 |

完成后在客户端的 **API 服务器** 填入 `https://remote.example.com:8443`，**ID 服务器** 填入 `remote.example.com`（或 `remote.example.com:21116`），浏览器访问 `https://remote.example.com:8443` 即可在 Web 远控中享受满血 WebCodecs GPU 硬件加速。

---

## 方案三：TrueNAS SCALE / 1Panel / Unraid 模板

- **TrueNAS SCALE（内置 `apps` 568:568 非 root）**：直接使用 [deploy/truenas-scale-compose.yml](../deploy/truenas-scale-compose.yml)
- **1Panel / CasaOS / Unraid / Dockge**：直接使用 [deploy/1panel-compose.yml](../deploy/1panel-compose.yml)
