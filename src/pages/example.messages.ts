import { defineMessages } from "../i18n/core";

export const exampleMessages = defineMessages({
  title: "工作台",
  project: {
    title: "当前项目",
    name: "名称",
    id: "编号",
    description: "描述",
    noDescription: "未填写",
  },
  empty: {
    title: "尚未打开项目",
    description: "选择或新建一个项目后，可在这里查看项目内容。",
  },
  note: {
    title: "项目备注",
    description: "备注保存在项目内，随项目复制和导出；保存时间只记录在本机。",
    label: "备注",
    savedAt: "本机上次保存：{time}",
    neverSaved: "尚未在本机保存",
    unsaved: "有未保存的修改",
    save: "保存备注",
  },
  report: {
    title: "示例报告",
    description:
      "后台分步生成报告，写入启动时所属的项目。生成中可以取消，切换到其他项目后报告仍写回原项目。",
    progress: "报告生成进度",
    cancelling: "正在取消…",
    empty: "尚未生成报告",
    start: "生成报告",
    cancel: "取消生成",
  },
  settings: {
    title: "示例模块",
    description: "业务模块在应用设置中保存自己的选项。",
    pageSize: "每页条数",
    save: "保存",
  },
  projectSettings: {
    reportTitle: "示例报告标题",
    save: "保存项目设置",
  },
});
