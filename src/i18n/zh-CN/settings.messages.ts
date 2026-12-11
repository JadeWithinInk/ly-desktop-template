import { defineMessages } from "../core";

export const settings = defineMessages({
  settings: {
    title: "设置",
    appearance: "外观",
    theme: "主题",
    system: "跟随系统",
    light: "浅色",
    dark: "深色",
    language: "界面语言",
    languageHint:
      "跟随系统时按 Windows 显示语言选择，不支持的语言显示为简体中文。切换后立即生效。",
    project: {
      title: "项目设置",
      description:
        "保存在当前项目「{name}」中，随项目复制、导出和导入；切换项目后显示该项目的设置。",
      empty: "尚未打开项目。打开或新建项目后可修改项目设置。",
    },
  },
  mcp: {
    title: "本机 MCP",
    description: "启用后，本机客户端可连接此应用注册的工具。",
    running: "运行中",
    stopped: "已关闭",
    enable: "启用本机服务",
    port: "监听端口",
    apply: "应用设置",
  },
  license: {
    title: "软件授权",
    local: "本机授权",
    unconfigured: "待配置",
    unactivated: "未激活",
    valid: "有效",
    expiring: "即将到期",
    expired: "已到期",
    invalid: "证书无效",
    recovery: "需要处理",
    id: "授权编号",
    expiresAt: "到期时间",
    sync: "更新授权",
    secret: "激活凭据",
    activate: "激活授权",
  },
});
