import express from "express";
import { once } from "node:events";
import type { AddressInfo, Socket } from "node:net";
import type { Server } from "node:http";
import { initializeMcpRuntime, stopMcpRuntime } from "@openflow/server/mcp";
import { startAutomations, stopAutomations } from "@openflow/server/agent/automations";
import { languageRequest, translateError, translateMessage } from "@openflow/server/i18n";
import { isEnabled, startMultiTenantRuntime, stopMultiTenantRuntime } from "@openflow/server/multiTenant";

export default async function createDesktopConnection(app: express.Express, _directory: string, mcpEntry: string,
  onNavigate: (port: number, remote: boolean, hostMode: boolean) => void, _onError: (error: unknown) => void) {
  let closed = false;
  let hostMode = isEnabled();
  let server: Server | undefined;
  const sockets = new Set<Socket>();

  const gateway = express();
  gateway.use(languageRequest);
  let origin = "";
  gateway.use((req, res, next) => {
    const localSocket = ["127.0.0.1", "::1", "::ffff:127.0.0.1"].includes(req.socket.remoteAddress ?? "");
    const source = req.get("origin");
    const referer = req.get("referer");
    if (!localSocket || `http://${req.get("host")}` !== origin ||
      source !== undefined && source !== origin || referer !== undefined && !referer.startsWith(`${origin}/`)) {
      return void res.sendStatus(403);
    }
    if (closed) return void res.status(409).json({ message: translateMessage("桌面服务正在关闭") });
    res.set("Cache-Control", "no-store");
    if (req.method === "GET" && req.path === "/") {
      const target = new URL(req.originalUrl, origin);
      target.searchParams.set("desktop", "1");
      target.searchParams.delete("remote");
      if (`${target.pathname}${target.search}` !== req.originalUrl) return void res.redirect(`${target.pathname}${target.search}`);
    }
    next();
  });
  gateway.use(app);
  gateway.use((error: unknown, _req: express.Request, res: express.Response, next: express.NextFunction) => {
    if (res.headersSent) return next(error);
    res.status(500).json({ message: error instanceof Error ? translateError(error) : translateMessage("桌面服务异常") });
  });

  server = gateway.listen(0, "127.0.0.1");
  server.on("connection", socket => { sockets.add(socket); socket.once("close", () => sockets.delete(socket)); });
  await once(server, "listening");
  const port = (server.address() as AddressInfo).port;
  origin = `http://127.0.0.1:${port}`;
  await startMultiTenantRuntime(app, enabled => {
    if (closed) return;
    if (enabled) hostMode = true;
    if (hostMode && server?.listening) onNavigate(port, false, hostMode);
  });
  await initializeMcpRuntime(app, origin, mcpEntry);
  startAutomations();

  return {
    get port() { return port; },
    get remote() { return false; },
    get hostMode() { return hostMode; },
    async close() {
      closed = true;
      await stopAutomations();
      await stopMultiTenantRuntime(app);
      await stopMcpRuntime();
      if (!server) return;
      await new Promise<void>(resolve => {
        server!.close(() => resolve());
        for (const socket of sockets) socket.destroy();
      });
    },
  };
}
