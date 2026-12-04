import { copyFile, mkdir, readFile, rename, rm } from "@openflow/file";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";
import vue from "@vitejs/plugin-vue";
import { pluginI18n } from "@openflow/i18n/plugin";
import { localModelDefinitionsSchema, mergeLocalModelDeclarations, type LocalModelDefinition } from "@openflow/plugin-server/localModels";
import type { Rule } from "@form-create/element-ui";
import { z } from "zod";
import postcssConfig from "../../postcss.config.ts";

const tiptapGlobals = {
  "@tiptap/core": "openflowTiptapHost.core",
  "@tiptap/vue-3": "openflowTiptapHost.vue3",
  "@tiptap/starter-kit": "openflowTiptapHost.starterKit",
  "@tiptap/markdown": "openflowTiptapHost.markdown",
  "@tiptap/extension-find-and-replace": "openflowTiptapHost.findAndReplace",
  "@tiptap/extension-highlight": "openflowTiptapHost.highlight",
  "@tiptap/extension-image": "openflowTiptapHost.image",
  "@tiptap/extension-list": "openflowTiptapHost.list",
  "@tiptap/extension-subscript": "openflowTiptapHost.subscript",
  "@tiptap/extension-superscript": "openflowTiptapHost.superscript",
  "@tiptap/extension-table": "openflowTiptapHost.table",
  "@tiptap/extension-text-align": "openflowTiptapHost.textAlign",
  "@tiptap/pm/model": "openflowTiptapHost.model",
  "@tiptap/pm/state": "openflowTiptapHost.state",
  "@tiptap/pm/view": "openflowTiptapHost.view",
  "marked": "openflowTiptapHost.marked",
  "dompurify": "openflowTiptapHost.dompurify",
};

export interface NodeConfig {
  localModels?: LocalModelDefinition[];
  name: string;
  displayName: string;
  author: string;
  github: string;
  configRules?: Rule[];
  serverTool?: string;
}

export function createNodeConfig(config: NodeConfig, configUrl: string, options: { outDir?: string; syncToData?: boolean } = {}) {
  const { name: nodeName } = config;
  const metadata = {
    localModels: localModelDefinitionsSchema.optional().parse(config.localModels),
    displayName: config.displayName.trim(),
    author: config.author.trim(),
    github: config.github.trim(),
    configRules: z.array(z.record(z.string(), z.json())).max(100).parse(config.configRules ?? []),
  };
  if (!metadata.displayName) throw new Error("插件显示名不能为空");
  if (metadata.github) {
    const githubUrl = new URL(metadata.github);
    if (githubUrl.origin !== "https://github.com" || githubUrl.username || githubUrl.password) throw new Error("GitHub 地址必须是 https://github.com 下的地址");
  }
  const root = fileURLToPath(new URL(".", configUrl));
  if (!/^[a-z][a-zA-Z0-9]*$/.test(nodeName)) throw new Error(`节点名必须使用小驼峰：${nodeName}`);
  const fileName = `${nodeName}.umd.js`;
  const outDir = options.outDir ? resolve(root, options.outDir) : fileURLToPath(new URL("../../build/nodes", import.meta.url));
  const dataDir = fileURLToPath(new URL("../../data/nodes", import.meta.url));
  let syncToData = options.syncToData ?? process.env.NODE_ENV === "dev";

  return defineConfig({
    root,
    css: { postcss: postcssConfig },
    plugins: [
      pluginI18n(root),
      vue({ features: {
        // 每个节点都独立构建，同名相对路径的组件在同一张画布上也要隔离样式。
        componentIdGenerator: (path, source, isProduction, getHash) => getHash(`node:${nodeName}/${path}${isProduction ? source : ""}`),
      } }),
      {
        name: "syncNodeFile",
        enforce: "post",
        configResolved(resolvedConfig) {
          if (options.syncToData === undefined) syncToData ||= Boolean(resolvedConfig.build.watch) || resolvedConfig.mode === "development";
        },
        async generateBundle(_options, bundle) {
          const chunk = bundle[fileName];
          if (!chunk || chunk.type !== "chunk") throw new Error(`未生成节点文件：${fileName}`);
          if (Object.keys(bundle).length !== 1) throw new Error(`节点必须构建为单个脚本，不能包含未内联的资源：${nodeName}`);
          const packagePath = resolve(root, "package.json");
          this.addWatchFile(packagePath);
          const packageInfo = JSON.parse(await readFile(packagePath, "utf8"));
          const version = typeof packageInfo.version === "string" ? packageInfo.version.trim() : "";
          if (!version) throw new Error(`节点 package.json 缺少有效的 version：${nodeName}`);
          const readmePath = resolve(root, "readme.md");
          this.addWatchFile(readmePath);
          const readme = await readFile(readmePath, "utf8").catch((error: NodeJS.ErrnoException) => {
            if (error.code === "ENOENT") return "";
            throw error;
          });
          let serverTool: string | undefined;
          let localModels = metadata.localModels;
          if (config.serverTool !== undefined) {
            const toolPath = resolve(root, config.serverTool);
            this.addWatchFile(toolPath);
            serverTool = await readFile(toolPath, "utf8");
            const toolHeader = serverTool.match(/^\/\*! openflowTool:([^\r\n]*) \*\/(?:\r?\n|$)/)?.[1];
            const toolMetadata = toolHeader && JSON.parse(toolHeader);
            if (!toolMetadata || toolMetadata.name !== nodeName || Buffer.byteLength(serverTool, "utf8") > 20 * 1024 * 1024) {
              throw new Error(`节点配套服务必须是同名且不超过 20 MB 的已构建工具：${nodeName}`);
            }
            if (toolMetadata.localModels !== undefined) localModels = mergeLocalModelDeclarations(localModels, toolMetadata.localModels);
          }
          // 压缩后再写入，防止元数据注释被移除。
          chunk.code = `/*! openflowNode:${JSON.stringify({ ...metadata, localModels, version, readme, ...(serverTool ? { serverTool } : {}) }).replaceAll("/", "\\u002f")} */\n${chunk.code}`;
          if (Buffer.byteLength(chunk.code, "utf8") > 20 * 1024 * 1024) throw new Error(`节点与配套服务合计不能超过 20 MB：${nodeName}`);
        },
        async writeBundle() {
          if (!syncToData) return;
          await mkdir(dataDir, { recursive: true });
          const targetPath = resolve(dataDir, fileName);
          const tempPath = `${targetPath}.${crypto.randomUUID()}.tmp`;
          try {
            await copyFile(resolve(outDir, fileName), tempPath);
            await rename(tempPath, targetPath);
          } finally {
            await rm(tempPath, { force: true });
          }
        },
      },
    ],
    define: { "process.env.NODE_ENV": JSON.stringify("production") },
    build: {
      outDir,
      // ACT: 单包构建不清公共产物目录，由根 build:nodes 在批量构建前统一清理。
      emptyOutDir: false,
      assetsInlineLimit: Number.MAX_SAFE_INTEGER,
      cssCodeSplit: true,
      lib: {
        entry: resolve(root, "src/index.vue"),
        name: `openflowNodes.${nodeName}`,
        formats: ["umd"],
        fileName: () => fileName,
      },
      rolldownOptions: {
        external: ["vue", "@vue/runtime-core", "@vue/runtime-dom", "@vue-flow/core", "element-plus", "three", "@openflow/model-icons", "@earendil-works/pi-agent-core", "@earendil-works/pi-ai", ...Object.keys(tiptapGlobals)],
        output: {
          exports: "default",
          globals: {
            ...tiptapGlobals,
            vue: "openflowNodeHost.vue",
            "@vue/runtime-core": "openflowNodeHost.vue",
            "@vue/runtime-dom": "openflowNodeHost.vue",
            "@vue-flow/core": "openflowNodeHost.vueFlow",
            "element-plus": "openflowNodeHost.elementPlus",
            three: "openflowNodeHost.three",
            "@openflow/model-icons": "openflowNodeHost.modelIcons",
            "@earendil-works/pi-agent-core": "openflowNodeHost.ai",
            "@earendil-works/pi-ai": "openflowNodeHost.ai",
            "openflow:i18n": "openflowNodeHost.i18n",
          },
        },
      },
    },
  });
}
