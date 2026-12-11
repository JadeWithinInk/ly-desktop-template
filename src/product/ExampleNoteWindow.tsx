import { useApp } from "../app/state";
import { ProjectNote } from "./ExamplePage";

// 备注窗口绑定打开时的项目，不随主窗口切换项目；项目删除后框架关闭该窗口
export function ExampleNoteWindow() {
  const { active } = useApp();
  if (!active) return null;
  return <ProjectNote key={active.id} projectId={active.id} inWindow />;
}
