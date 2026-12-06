import { addressbook } from "./addressbook";
import { common } from "./common";
import { fleet } from "./fleet";
import { ops } from "./ops";
import { remote } from "./remote";
import { security } from "./security";

export const zhCN = {
  ...common,
  ...fleet,
  ...addressbook,
  ...security,
  ...ops,
  ...remote,
} as const;

export type TranslationKey = keyof typeof zhCN;
