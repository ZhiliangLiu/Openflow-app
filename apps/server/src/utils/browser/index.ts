import { createBrowserRuntime } from "@openflow/tool-browser/host";
import type { ToolContext } from "@openflow/tools-scaffold/runtime";
import { getRuntimePlatform } from "@/lib/platform";

export const browserRuntime = createBrowserRuntime();

export function createBrowserContext(cwd: string): ToolContext["browser"] {
  if (!getRuntimePlatform().browserSupported) return;
  return { execute: (sessionId, args, config, signal, onUpdate) => browserRuntime.execute(cwd, sessionId, args, config, signal, onUpdate) };
}

export function closeBrowsers() {
  return browserRuntime.closeAll();
}
