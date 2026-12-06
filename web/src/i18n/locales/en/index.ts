import { addressbook } from "./addressbook";
import { common } from "./common";
import { fleet } from "./fleet";
import { ops } from "./ops";
import { remote } from "./remote";
import { security } from "./security";
import type { TranslationKey } from "../zh-CN";

export const en: Record<TranslationKey, string> = {
  ...common,
  ...fleet,
  ...addressbook,
  ...security,
  ...ops,
  ...remote,
};
