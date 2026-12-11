import { defineMessages } from "../core";

export const about = defineMessages({
  about: {
    title: "关于",
    fallbackName: "桌面应用",
    version: "版本",
    commit: "源码修订",
    builtAt: "构建时间",
    dataDir: "数据目录",
    logDir: "日志目录",
    openLog: "打开当前日志",
  },
  diagnostics: {
    title: "诊断信息",
    description:
      "将运行日志、应用与设置信息、授权状态摘要和项目概况打包为 zip，供技术支持排查问题。诊断包不含授权凭据、设备密钥和项目内容。",
    running: "正在生成诊断包，可继续使用其他功能…",
    saved: "诊断包已保存到 {path}",
    exporting: "正在导出…",
    export: "导出诊断包",
    send: "发送给技术支持",
    sending: "正在发送…",
    sendTitle: "将诊断包发送给技术支持？",
    sendIntro:
      "诊断包将通过 HTTPS 发送到 {destination}，内容与“导出诊断包”相同：",
    contentItem: "{path}：{description}",
    sendExtra:
      "同时附带应用名称、版本、源码修订、构建时间、随机生成的匿名安装编号，以及下面填写的问题描述和联系方式。",
    excludedTitle: "不会发送：",
    descriptionLabel: "问题描述（可选）",
    descriptionPlaceholder: "发生了什么，在哪一步出现",
    contactLabel: "联系方式（可选）",
    contactHint: "便于技术支持联系您，例如姓名与电话或邮箱",
    cancel: "取消",
    confirmSend: "同意并发送",
    autoSend: "异常退出后自动发送诊断包",
    autoSendHint:
      "开启后，应用启动时如发现上次运行异常退出，会自动发送一份诊断包（不含问题描述和联系方式）。关闭时由您决定是否发送。",
    uploadProgress: "诊断包发送进度",
    uploadCancelled: "已取消发送诊断包。",
    misconfigured: "诊断回传配置有误，无法发送：{problem}",
    crashTitle: "上次运行异常退出",
    crashBody:
      "上次运行（版本 {version}，{time} 启动）未正常结束。是否将诊断包发送给技术支持，帮助排查原因？",
    crashPanicBody:
      "上次运行（版本 {version}，{time} 启动）中发生了程序错误。是否将诊断包发送给技术支持，帮助排查原因？",
    crashUnknownBody:
      "上次运行未正常结束。是否将诊断包发送给技术支持，帮助排查原因？",
    crashDecline: "不发送",
    crashReview: "查看并发送",
  },
  update: {
    title: "在线更新",
    available: "发现新版本 {version}",
    current: "当前已是最新版本",
    unconfigured: "此应用尚未配置更新源。",
    unavailable: "未取得可用更新。",
    waiting: "等待更新检查结果。",
    browser: "在桌面应用中检查更新。",
    downloadProgress: "更新下载进度",
    downloaded: "正在下载 {version}：已下载 {downloaded}",
    downloading: "正在下载 {version}：{percent}（{downloaded} / {total}）",
    installProgress: "更新安装进度",
    installing:
      "{version} 下载完成，正在校验更新包签名。校验通过后应用会自动关闭并运行安装程序，安装完成后重新打开。",
    failed: "{version} 未安装，继续使用当前版本。{error}",
    checking: "正在检查…",
    check: "检查更新",
    updating: "正在更新…",
    install: "安装更新",
    confirmTitle: "下载并安装更新？",
    later: "稍后",
    confirm: "下载并安装",
    confirmBody:
      "应用将下载 {version} 更新包并校验签名，下载期间可以继续使用。校验通过后应用会自动关闭并运行安装程序，安装完成后重新打开，请先保存正在编辑的内容。",
    channel: "更新通道",
    channelStable: "正式版",
    channelBeta: "测试版",
    channelStableHint:
      "只接收正式版。从测试版切回时不会降级：当前版本高于最新正式版时，等正式版超过当前版本后再更新。",
    channelBetaHint:
      "提前接收测试版，新功能可能不够稳定。正式版发布后测试通道同样会收到。",
    channelFallback: "此应用未提供测试通道，按正式版检查更新。",
    rollbackAvailable: "当前版本已被发布方撤回，建议回退到 {version}",
    rollback: "回退到此版本",
    rollbackTitle: "回退到 {version}？",
    rollbackBody:
      "发布方已撤回当前版本。应用将下载 {version} 并校验签名，校验通过后自动关闭并运行安装程序，安装完成后重新打开，请先保存正在编辑的内容。若回退后设置或项目无法打开，请联系技术支持，用升级时自动生成的备份恢复。",
  },
});
