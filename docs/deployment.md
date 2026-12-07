# 风月德州：构建、部署与启动

本文覆盖玩家端、管理端、Rust 后端、PostgreSQL 和可选 Python 客服。首次本地开发请先阅读 [README](../README.md)。配置按 2026-12-07 代码整理；**Linux、systemd 与 Nginx 示例尚未在干净服务器实测**，不代表已经部署成功。

## 运行拓扑

| 服务 | 开发环境 | Linux 同机部署示例 |
| --- | --- | --- |
| 页面与代理 | Vite `127.0.0.1:5173` | Nginx 提供 `frontend/dist` 与同源代理 |
| Rust | `127.0.0.1:8000` | 同端口，由 systemd 托管 |
| Python 客服 | `127.0.0.1:8010` | 同端口，由 systemd 托管 |
| PostgreSQL | 本机 `5432` | 本机或受限私网，仅应用访问 |

前端使用当前域名的 `/api`、`/ws`。Rust 请求 Python 的地址固定为 `127.0.0.1:8010`，因此采用同机部署；若分容器/分主机，需要先改造地址和内部认证。仓库没有可直接使用的一键 Docker Compose，运行也不要求 Docker。

牌桌和完整牌局历史在内存中，当前按**单 Rust 实例**设计。数据库可用不代表多个实例的牌局状态会同步。Python 可不启动，AI 降级，其余独立业务模块仍可运行。

## Windows 构建与运行

依赖、数据库、邮件和开发启动命令见 [README](../README.md#本地安装与启动)。从仓库根目录的两个终端分别执行：

```powershell
Set-Location backend
cargo build --release
```

```powershell
Set-Location frontend
npm.cmd ci
npm.cmd run build
```

默认产物为 `backend/target/release/fengyue_texas_backend.exe` 和 `frontend/dist/`。设置 `CARGO_TARGET_DIR` 会改变 Rust 产物位置。

在**已设置 Rust 环境变量**的终端，从 `backend` 目录运行：

```powershell
.\target\release\fengyue_texas_backend.exe
```

exe 仅包含后端，仍需数据库、前端托管和可选 Python 环境。Windows 也需要 Web 服务器代理 `/api` 和 `/ws`，本地联调可继续使用 Vite 开发代理。当前 `vite preview` 没有业务代理，仅用于静态渲染检查。

### Windows 数据库辅助脚本

推荐新环境使用 README 的交互式 `psql` 建库方式。以下脚本运行前需检查参数与目录：

| 脚本 | 用途 / 必需参数 |
| --- | --- |
| [setup_postgres.ps1](../scripts/setup_postgres.ps1) | 已运行 PostgreSQL 的应用角色/数据库初始化；必须提供 `-AdminPassword` 和 `-AppPassword`，可调整 `-HostName`、`-Port`、`-Database`、`-AppUser` |
| [install_pgsql_zip.ps1](../scripts/install_pgsql_zip.ps1) | 对已解压 PostgreSQL ZIP 初始化并注册 Windows 服务；需管理员 PowerShell 和上述两个密码；默认 `-PgHome D:\xiangmu\pgsql`、服务名 `postgresql-xiangmu-18`，按本机修改 |

安装脚本不是下载器，不要对正在使用的数据目录重新初始化。旧的单密码命令不完整。脚本可能把连接串输出到控制台，不要公开含真实值的日志或截图。

## Linux 同机部署示例

以 Debian/Ubuntu + systemd + Nginx 为例，项目目录固定 `/srv/texas-holdem`、服务用户 `texas`。替换路径时需同步修改所有配置，避免覆盖已有应用。

### 1. 准备依赖与构建

由服务器管理员安装 Git、C/C++ 构建工具、Rust 当前 stable、Node.js 22.12+、npm、Python 3.11+ 及对应 venv/pip、PostgreSQL 与客户端、Nginx。创建非 root 服务用户 `texas`，赋予项目目录必要权限，并将源码放入 `/srv/texas-holdem`。

首次创建专用数据库：管理员可运行 `sudo -u postgres psql`，再使用 README 的角色、密码与建库 SQL。不要复制本机数据库或 Windows 虚拟环境作为公共安装包。

下面 Bash 命令由服务用户执行。Linux 需重新编译，Windows exe 不能作为 Linux 程序运行。

```bash
cd /srv/texas-holdem/backend
cargo build --release --locked
```

```bash
cd /srv/texas-holdem/frontend
npm ci
npm run build
```

```bash
cd /srv/texas-holdem/ai-service
python3 -m venv .venv
.venv/bin/python -m pip install -r requirements.txt
```

Python 依赖目前使用范围版本，部署时应记录实际版本；Rust、Node 使用仓库锁文件。不要复制 Windows 的 `.venv`、`node_modules` 或编译目录到 Linux。

### 2. 配置环境

由管理员创建 `/etc/texas-holdem/` 和以下两个文件，真实值仅在服务器填写。文件可设为 root 所有、权限 `0600`，由 systemd 在降权启动前读取。

`/etc/texas-holdem/backend.env`：

```dotenv
DATABASE_URL=postgresql://texas_user:<url-encoded-app-password>@127.0.0.1:5432/texas_holdem
ADMIN_TOKEN=<long-random-admin-token>
BIND_ADDR=127.0.0.1:8000
CORS_ORIGINS=https://texas.example.com
RESEND_API_KEY=<your-resend-api-key>
EMAIL_CODE_SECRET=<random-secret-at-least-32-characters>
RATE_LIMIT_REQUESTS=60
RATE_LIMIT_WINDOW_SECONDS=60
SUPPORT_RATE_LIMIT_REQUESTS=600
SUPPORT_RATE_LIMIT_WINDOW_SECONDS=60
RUST_LOG=fengyue_texas_backend=info
```

`/etc/texas-holdem/support.env`：

```dotenv
SUPPORT_DEEPSEEK_API_KEY=<your-model-api-key>
SUPPORT_DEEPSEEK_BASE_URL=https://api.deepseek.com
SUPPORT_DEEPSEEK_MODEL=<available-tool-calling-model>
SUPPORT_LLM_MAX_TOKENS=1024
```

域名和 `<...>` 都是占位符，按实际配置替换。环境文件用 `KEY=value`，不写 PowerShell 语法。Python 支持进程环境，不要求服务器再额外创建 `.env`。

### 3. systemd 服务

以下文件需在服务器创建，仓库不会自动安装。

`/etc/systemd/system/texas-support.service`：

```ini
[Unit]
Description=Texas Holdem AI Support
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User=texas
Group=texas
WorkingDirectory=/srv/texas-holdem/ai-service
EnvironmentFile=/etc/texas-holdem/support.env
ExecStart=/srv/texas-holdem/ai-service/.venv/bin/python -m uvicorn main:app --host 127.0.0.1 --port 8010
Restart=on-failure
RestartSec=5
UMask=0077
NoNewPrivileges=true

[Install]
WantedBy=multi-user.target
```

`/etc/systemd/system/texas-backend.service`：

```ini
[Unit]
Description=Texas Holdem Rust Backend
After=network-online.target postgresql.service
Wants=network-online.target

[Service]
Type=simple
User=texas
Group=texas
WorkingDirectory=/srv/texas-holdem/backend
EnvironmentFile=/etc/texas-holdem/backend.env
ExecStart=/srv/texas-holdem/backend/target/release/fengyue_texas_backend
Restart=on-failure
RestartSec=5
UMask=0077
NoNewPrivileges=true

[Install]
WantedBy=multi-user.target
```

若设置了 `CARGO_TARGET_DIR`，需调整 `ExecStart`。Python 可选，因此后端不设置对它的 `Requires`；服务器不使用开发模式 `--reload`。

配置和依赖准备好后，由管理员运行：

```bash
sudo systemctl daemon-reload
sudo systemctl enable --now texas-support.service
sudo systemctl enable --now texas-backend.service
sudo systemctl status texas-support.service texas-backend.service
```

不启用 AI 时跳过 support 服务。用 `journalctl -u texas-backend.service`、`journalctl -u texas-support.service` 检查日志，不公开含私人信息的原始日志。

### 4. Nginx 同源代理

以下 `server` 块放在 Nginx 的 HTTP 配置上下文，可用于内网 HTTP 联调。对外运行还需配置实际域名、有效 HTTPS 证书和 HTTP 跳转，下面不是可直接用于公网的完整 TLS 配置。

```nginx
server {
    listen 80;
    server_name texas.example.com;
    root /srv/texas-holdem/frontend/dist;
    index index.html;
    client_max_body_size 20m;

    # 内部指标从本机 8000 读取，不直接对外公开。
    location = /api/metrics {
        return 403;
    }

    location /api/ {
        # 不加尾部 /，保留后端需要的 /api/ 前缀。
        proxy_pass http://127.0.0.1:8000;
        proxy_http_version 1.1;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-Proto $scheme;
        proxy_read_timeout 60s;
    }

    location /ws/ {
        proxy_pass http://127.0.0.1:8000;
        proxy_http_version 1.1;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection "upgrade";
        proxy_set_header Host $host;
        proxy_read_timeout 3600s;
        # 避免默认请求日志记录 WebSocket URL 中的认证参数。
        access_log off;
    }

    location / {
        # /admin 和玩家入口都由同一个 React SPA 提供。
        try_files $uri $uri/ /index.html;
    }
}
```

Nginx 工作用户必须能读取静态文件及其父目录。按服务器现有站点启用方式启用配置，然后执行：

```bash
sudo nginx -t
sudo systemctl reload nginx
```

使用 HTTPS 后浏览器相应连接 `wss`。`CORS_ORIGINS` 应匹配真实前端来源；HTTP 联调时应临时设为相应 HTTP 来源。无需公开 8000、8010 和数据库端口，还需检查错误日志与上游日志是否记录了认证参数。

### 5. 首次启动验收

从服务器本机检查：

```bash
curl --fail http://127.0.0.1:8000/api/health/live
curl --fail http://127.0.0.1:8000/api/health/ready
curl --fail http://127.0.0.1:8010/health
```

最后一条仅在启用 AI 时检查。随后通过域名打开 `/` 和 `/admin`：配置发信设置，注册合成账号，验证登录、资产、多人牌局、记录与 AI/人工切换。浏览器网络面板应看到 `/ws/` 成功升级连接。健康接口成功不替代完整业务验收。

## 资源与更新注意事项

- Rust 启动自动执行 `db.rs` 建表/兼容变更；升级前检查差异并备份，没有统一自动降级迁移命令。
- 牌桌、连接与完整牌局历史保存在内存，重启会丢失。当前没有无损滚动更新机制，重启前需安排停止新对局并处理现有牌桌。
- 渠道图片按编译时 `CARGO_MANIFEST_DIR/recharge_images/{channel}` 查找；仅搬运二进制不会改变该路径。本文在固定源码目录构建运行，路径可配置化尚未实现，真实图片不随公开仓库提供。
- Python 知识文件要随源码部署，修改 Markdown 后需重启 Python。修改服务环境文件后，也要重启对应进程才生效。
- 前端部署 `dist`，保持静态资源与接口版本匹配，不用 Vite 开发服务替代正式托管。

## 备份与回滚

更新前记录源码提交、依赖版本、配置变更，并备份数据库。备份含私人数据，存入受限目录或独立存储，不进 Git 或 Web 静态目录。

Windows 已有 [backup_postgres.ps1](../scripts/backup_postgres.ps1)、[restore_postgres_verify.ps1](../scripts/restore_postgres_verify.ps1)，环境变量见[运维说明](operations.md)。Linux 可使用 `pg_dump` / `pg_restore`，凭据从受保护配置或交互提示读取。恢复演练仅在单独的空测试库进行，由具备权限的数据库角色操作。

应用回滚顺序：

1. 暂停对外访问，处理活跃牌桌，保留故障日志与版本信息。
2. 确认旧代码与现有数据库 schema 兼容；兼容时回到已记录版本，在固定目录重建 Rust/前端，恢复对应 Python 依赖与知识文件。
3. 重启服务，检查就绪与业务流程后恢复流量。
4. schema 不兼容时单独制定迁移/恢复方案。旧备份可能缺失备份后的业务数据，不能作为普通代码回滚自动恢复。

systemd 自动重启不等于数据恢复，数据库也不能还原已丢失的内存牌桌。容量、共享限流、多人管理权限、内部认证和干净环境复现仍需在目标环境验收。
