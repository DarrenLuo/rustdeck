import { addressbook } from "./addressbook";
import { common } from "./common";
import { fleet } from "./fleet";
import { ops } from "./ops";
import { security } from "./security";

export const zhCN = {
  ...common,
  ...fleet,
  ...addressbook,
  ...security,
  ...ops,
} as const;

export type TranslationKey = keyof typeof zhCN;
