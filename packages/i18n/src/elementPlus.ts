import type { Locale } from "./index";
import zhCn from "./elementPlus/zhCn.json";
import en from "./elementPlus/en.json";

export const elementLocales = {
  "zh-CN": zhCn, en,
} satisfies Record<Locale, typeof en>;
