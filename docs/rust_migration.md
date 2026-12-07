# Rust 后端迁移说明

> 历史迁移记录。完整平台的功能、依赖、同源代理和启动步骤见 [README](../README.md)，服务器部署见 [部署指南](deployment.md)。下方“下一步”属于迁移当时的计划。

## 风月德州当前状态

- 后端主线已切到 `backend/`
- 前端继续保持在 `frontend/`
- 接口统一使用 `http://<host>:8000/api` 和 `ws://<host>:8000/ws/tables/{table_id}`

## 本机要求

Rust 已安装后，直接运行：

```powershell
rustc --version
cargo --version
```

## VS Code

```powershell
code .
```

建议安装扩展：

- `rust-lang.rust-analyzer`
- `vadimcn.vscode-lldb`

## 下一步

- 继续完善 Rust 后端的牌局逻辑和实时同步
- 保持前端协议不变，降低联调成本
