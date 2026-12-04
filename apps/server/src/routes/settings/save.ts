import u from "@/utils";
import { Router } from "express";
import { z } from "zod";
import { validateFields } from "@/lib/middleware";
import { success } from "@/lib/responseFormat";
import { maxSystemPromptLength } from "@/agent/runtime/prompt";
import { t } from "@/lib/i18n";
import { providerSchema } from "@/utils/ai";
import { nodeToolPermissionsSchema } from "@openflow/tool-canvas/runtime";

const router = Router();
let saveQueue = Promise.resolve();

export default router.put("/", validateFields({
  expectedRevision: z.number().int().min(0).max(2147483646).optional(),
  settings: z.record(z.string(), z.json()).and(z.object({
    agentSystemPrompt: z.string().max(maxSystemPromptLength, { error: () => t`系统提示词不能超过 ${maxSystemPromptLength} 个字符` }).optional(),
    agentNodeTools: nodeToolPermissionsSchema.optional(),
    customProviders: z.array(providerSchema.extend({
      id: z.string().min(1), label: z.string(),
    })).optional(),
    multiTenantEnabled: z.boolean().optional(),
    mcp: z.object({ enabled: z.boolean().optional(), token: z.string().optional(), port: z.number().int().min(1).max(65535).optional() }).optional(),
  })),
}), async (req, res) => {
  u.mcpControl.assertAppRequest(req);
  const { settings } = req.body;
  const user = u.multiTenant.requestIdentity(req);
  if (user?.role === "user") {
    const saved = await u.multiTenant.writeUserSettings(user.id, u.multiTenant.userSettings(settings), req.body.expectedRevision);
    res.set("X-Openflow-Settings-Revision", String(saved.revision));
    return res.json(success({ multiTenantEnabled: true, aiModels: await u.ai.listAiModels() }, "设置已保存"));
  }
  // ACT: 串行保存完整快照，避免较早的请求覆盖较晚的配置。
  const saving = saveQueue.then(async () => {
    if (res.locals.multiTenantWeb === true && user?.role === "admin") {
      const previousSettings = u.conf.get("settings", {});
      const creationSettings = { ...previousSettings };
      for (const field of Object.keys(u.multiTenant.userSettings(previousSettings, true))) delete creationSettings[field];
      Object.assign(creationSettings, u.multiTenant.userSettings(settings, true));
      u.cleanNodeMenuSettings(creationSettings);
      u.conf.set("settings", creationSettings);
      return { aiModels: await u.ai.listAiModels(), nodeMenu: u.conf.get("settings.general.nodeMenu") ?? null, multiTenantEnabled: u.multiTenant.isEnabled() };
    }
    u.removeLegacySettings(settings);
    u.cleanNodeMenuSettings(settings);
    // 开关只由超管接口修改；保存时读取最新值，避免其他页面的旧快照覆盖。
    settings.multiTenantEnabled = u.multiTenant.isEnabled();
    u.conf.set("settings", settings);
    await u.mcpRuntime.reloadMcpRuntime();
    return { customProviders: settings.customProviders ?? [], mediaProviderConfigs: settings.mediaProviderConfigs ?? {},
      aiModels: await u.ai.listAiModels(), nodeMenu: u.conf.get("settings.general.nodeMenu") ?? null, multiTenantEnabled: u.multiTenant.isEnabled() };
  });
  saveQueue = saving.then(() => {}, () => {});
  res.json(success(await saving, "设置已保存"));
});
