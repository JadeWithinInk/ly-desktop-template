import { defineMessages } from "../core";

export const a11y = defineMessages({
  a11y: {
    skipToContent: "跳到主内容",
    pageOpened: "已打开{title}",
    unsavedItems: "：{items}",
  },
  keyboard: {
    goTo: "打开“{page}”",
    openSettings: "打开设置",
    switchProject: "切换项目",
    nextRegion: "焦点移到下一区域（标题栏、侧栏、主内容）",
    previousRegion: "焦点移到上一区域",
    showHelp: "快捷键一览",
    saveAll: "保存全部修改",
    help: {
      title: "快捷键一览",
      intro:
        "Tab 与 Shift+Tab 在可操作元素间移动，Enter 或空格激活，Esc 关闭对话框和弹出层。",
      page: "当前页面",
      global: "全局",
      action: "操作",
      keys: "快捷键",
      inInput: "输入框内也可用",
      or: " 或 ",
      empty: "当前没有可用的快捷键。",
    },
    switcher: {
      title: "切换项目",
      search: "搜索项目",
      hint: "输入名称筛选，上下方向键选择，Enter 切换。",
      results: "项目列表",
      current: "当前项目",
      empty: "没有匹配的项目。",
      noProjects: "还没有项目。",
    },
  },
});
