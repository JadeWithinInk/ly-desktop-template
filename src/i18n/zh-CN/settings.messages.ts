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
  tray: {
    title: "后台运行与开机启动",
    description: "关闭窗口后继续在通知区域运行，或在登录 Windows 时自动启动。",
    closeToTray: "关闭窗口时最小化到托盘",
    closeToTrayHint:
      "开启后点关闭按钮只隐藏窗口，后台任务继续运行；单击托盘图标恢复窗口，右键选择“退出”完全退出。",
    launchAtLogin: "登录 Windows 时自动启动",
    startHidden: "启动时最小化到托盘",
    startHiddenHint: "仅在登录时自动启动时生效，手动打开应用仍显示窗口。",
    enabledElsewhere:
      "开机自启动已在应用之外被开启（例如重新安装或其他工具），设置已按实际状态更新。",
    removedElsewhere:
      "开机自启动项已在应用之外被删除，设置已按实际状态更新为关闭。",
    disabledBySystem:
      "开机自启动已在任务管理器或系统设置的“启动应用”中被禁用，设置已按实际状态更新为关闭；在此重新开启会同时解除系统中的禁用。",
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
