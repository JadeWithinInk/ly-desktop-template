import { afterEach, describe, expect, test, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import "@testing-library/jest-dom/vitest";
import { useRef, useState } from "react";
import {
  canRedo,
  canUndo,
  createHistory,
  isDirty,
  markSaved,
  record,
  redo,
  undo,
} from "../src/app/history";
import {
  ShortcutsProvider,
  findConflicts,
  formatShortcut,
  normalizeKeys,
  useShortcut,
  type Binding,
  type ShortcutOptions,
} from "../src/app/shortcuts";
import { createI18n } from "../src/i18n";

afterEach(cleanup);

describe("撤销栈", () => {
  test("连续输入在合并窗口内合并为一步，超出窗口或换了来源则另起一步", () => {
    let h = createHistory("", { mergeWindow: 1000 });
    h = record(h, "a", { merge: "typing", now: 0 });
    h = record(h, "ab", { merge: "typing", now: 500 });
    h = record(h, "abc", { merge: "typing", now: 900 });
    expect(h.past.map((e) => e.value)).toEqual([""]);
    h = record(h, "abcd", { merge: "typing", now: 2500 });
    h = record(h, "abcd!", { merge: "paste", now: 2600 });
    expect(h.past.map((e) => e.value)).toEqual(["", "abc", "abcd"]);
    h = undo(undo(h));
    expect(h.present.value).toBe("abc");
    h = redo(h);
    expect(h.present.value).toBe("abcd");
  });

  test("超过上限时丢弃最早的步骤", () => {
    let h = createHistory(0, { limit: 3 });
    for (let i = 1; i <= 5; i++) h = record(h, i);
    expect(h.past.map((e) => e.value)).toEqual([2, 3, 4]);
    while (canUndo(h)) h = undo(h);
    expect(h.present.value).toBe(2);
  });

  test("撤销回到保存点后不算未保存，新的修改清空重做", () => {
    let h = createHistory("初稿");
    expect(isDirty(h)).toBe(false);
    h = record(h, "二稿");
    h = markSaved(h);
    expect(isDirty(h)).toBe(false);
    h = record(h, "三稿");
    expect(isDirty(h)).toBe(true);
    h = undo(h);
    expect(isDirty(h)).toBe(false);
    h = undo(h);
    expect(isDirty(h)).toBe(true);
    expect(canRedo(h)).toBe(true);
    h = record(h, "改写");
    expect(canRedo(h)).toBe(false);
  });

  test("保存点上的内容不会被后续连续输入合并掉", () => {
    let h = createHistory("", { mergeWindow: 1000 });
    h = record(h, "a", { merge: "typing", now: 0 });
    h = markSaved(h);
    h = record(h, "ab", { merge: "typing", now: 100 });
    h = undo(h);
    expect(h.present.value).toBe("a");
    expect(isDirty(h)).toBe(false);
  });

  test("保存期间继续输入，只把发起保存时的版本记为保存点", () => {
    let h = createHistory("");
    h = record(h, "a");
    const saving = h.present.id;
    h = record(h, "ab");
    h = markSaved(h, saving);
    expect(isDirty(h)).toBe(true);
    h = undo(h);
    expect(isDirty(h)).toBe(false);
  });
});

function Harness({
  bindings,
}: {
  bindings: { keys: string; name: string; options?: ShortcutOptions }[];
}) {
  const [log, setLog] = useState<string[]>([]);
  return (
    <>
      {bindings.map((b) => (
        <Bind
          key={b.name}
          {...b}
          onFire={() => setLog((l) => [...l, b.name])}
        />
      ))}
      <output data-testid="log">{log.join(",")}</output>
    </>
  );
}

function Bind({
  keys,
  options,
  onFire,
}: {
  keys: string;
  options?: ShortcutOptions;
  onFire: () => void;
}) {
  useShortcut(keys, onFire, options);
  return null;
}

function Editor({ onUndo }: { onUndo: () => void }) {
  const owned = useRef<HTMLDivElement>(null);
  useShortcut("Ctrl+Z", onUndo, { inInput: owned });
  return (
    <>
      <div ref={owned}>
        <textarea aria-label="接管" />
      </div>
      <input aria-label="其他" />
    </>
  );
}

const press = (target: Element | Window, init: KeyboardEventInit) =>
  fireEvent.keyDown(target, init);
const ctrlZ = { key: "z", code: "KeyZ", ctrlKey: true };

describe("快捷键", () => {
  test("写法规范化，显示文案走消息表", () => {
    expect(normalizeKeys("Shift+Ctrl+Z")).toBe("ctrl+shift+z");
    expect(normalizeKeys("control + s")).toBe("ctrl+s");
    expect(() => normalizeKeys("Ctrl+Shift")).toThrow();
    const { t } = createI18n("zh-CN");
    expect(formatShortcut("ctrl+shift+z", t)).toBe("Ctrl+Shift+Z");
  });

  test("页面作用域优先于全局；卸载后回落到全局", () => {
    const view = render(
      <ShortcutsProvider>
        <Harness
          bindings={[
            { keys: "Ctrl+S", name: "全局", options: { scope: "global" } },
            { keys: "Ctrl+S", name: "页面" },
          ]}
        />
      </ShortcutsProvider>,
    );
    press(document.body, { key: "s", code: "KeyS", ctrlKey: true });
    expect(screen.getByTestId("log")).toHaveTextContent("页面");
    view.rerender(
      <ShortcutsProvider>
        <Harness
          bindings={[
            { keys: "Ctrl+S", name: "全局", options: { scope: "global" } },
          ]}
        />
      </ShortcutsProvider>,
    );
    press(document.body, { key: "S", code: "KeyS", ctrlKey: true });
    expect(screen.getByTestId("log")).toHaveTextContent("全局");
  });

  test("输入框内默认交给原生处理，模块声明接管的区域除外", () => {
    const onUndo = vi.fn();
    render(
      <ShortcutsProvider>
        <Editor onUndo={onUndo} />
      </ShortcutsProvider>,
    );
    const other = screen.getByLabelText("其他");
    expect(press(other, ctrlZ)).toBe(true);
    expect(onUndo).not.toHaveBeenCalled();
    expect(press(screen.getByLabelText("接管"), ctrlZ)).toBe(false);
    expect(onUndo).toHaveBeenCalledTimes(1);
    press(document.body, ctrlZ);
    expect(onUndo).toHaveBeenCalledTimes(2);
  });

  test("同一作用域重复注册在开发期报错，并可由 findConflicts 查出", () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => {});
    render(
      <ShortcutsProvider>
        <Harness
          bindings={[
            { keys: "Ctrl+Z", name: "甲" },
            { keys: "ctrl+z", name: "乙" },
            { keys: "Ctrl+Z", name: "丙", options: { scope: "global" } },
          ]}
        />
      </ShortcutsProvider>,
    );
    expect(error).toHaveBeenCalledTimes(1);
    expect(String(error.mock.calls[0][0])).toContain("ctrl+z");
    error.mockRestore();
    const handler = () => {};
    const binding = (id: string, scope: Binding["scope"]): Binding => ({
      id,
      keys: "ctrl+z",
      scope,
      inInput: false,
      handler,
    });
    const conflicts = findConflicts([
      binding("a", "page"),
      binding("b", "global"),
      binding("c", "page"),
    ]);
    expect(conflicts.map(([x, y]) => [x.id, y.id])).toEqual([["a", "c"]]);
  });

  test("模态对话框打开时不触发应用快捷键", () => {
    render(
      <ShortcutsProvider>
        <Harness bindings={[{ keys: "Ctrl+Z", name: "撤销" }]} />
        <div className="qs-modal-content" />
      </ShortcutsProvider>,
    );
    press(document.body, ctrlZ);
    expect(screen.getByTestId("log")).toHaveTextContent("");
  });
});
