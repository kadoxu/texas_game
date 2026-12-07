import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  server: {
    host: "0.0.0.0",
    port: 5173,
    // 允许 Cloudflare Quick Tunnel 转发生成的临时域名访问开发服务器。
    allowedHosts: [".trycloudflare.com"],
    // 外部只访问 Vite，API 与 WebSocket 由这里转发给 Rust。
    proxy: {
      "/api": {
        target: "http://127.0.0.1:8000",
        changeOrigin: true
      },
      "/ws": {
        target: "ws://127.0.0.1:8000",
        ws: true,
        changeOrigin: true
      }
    }
  }
});
