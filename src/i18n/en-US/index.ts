import framework from "../../../src-tauri/src/i18n/en-US.json";
import product from "../../../src-tauri/src/product/messages/en-US.json";
import { combineMessages, type BackendMessages } from "../core";
import type { Dictionary } from "../locales";
import { productMessagesEnUS } from "../../product/messages.en-US";
import { app } from "./app.messages";
import { projects } from "./projects.messages";
import { settings } from "./settings.messages";
import { about } from "./about.messages";

export const messages = combineMessages(
  { ...app, ...projects, ...settings, ...about },
  productMessagesEnUS,
) satisfies Dictionary;

export const backend = { ...framework, ...product } satisfies BackendMessages;
