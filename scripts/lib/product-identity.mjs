export const TEMPLATE_REPOSITORY =
  "https://github.com/JadeWithinInk/ly-desktop-template.git";
export const LINEAGE_FILE = "template.json";
export const TEMPLATE_IDENTIFIER = "com.liangyur.lydesktoptemplate";
export const TEMPLATE_URL_SCHEME = "com.liangyur.lydesktoptemplate";
export const IDENTITY_FILES = [
  "package.json",
  "src-tauri/Cargo.toml",
  "src-tauri/Cargo.lock",
  "src-tauri/tauri.conf.json",
  "index.html",
];
export const ICON_FILES = [
  ["src-tauri/icons/icon.ico", "icon.ico"],
  ["src-tauri/icons/icon.png", "icon.png"],
  ["public/app-icon.png", "icon.png"],
];
export const LOCK_FILES = ["pnpm-lock.yaml", "src-tauri/Cargo.lock"];

const reservedExtensions = [
  "bat",
  "cmd",
  "com",
  "dll",
  "exe",
  "json",
  "lnk",
  "msi",
  "ps1",
  "txt",
  "zip",
];

const reservedSchemes = [
  "http",
  "https",
  "file",
  "ftp",
  "ftps",
  "mailto",
  "tel",
  "sms",
  "javascript",
  "data",
  "about",
  "blob",
  "ws",
  "wss",
  "news",
  "nntp",
  "telnet",
  "ldap",
  "res",
  "shell",
];

export const fail = (message) => {
  throw new Error(message);
};

export const withDefaults = (identity) => ({
  ...identity,
  urlScheme: identity.urlScheme || identity.identifier,
});

export function validateIdentity({
  name,
  package: pkg,
  identifier,
  projectExtension,
  urlScheme,
}) {
  if (
    !name ||
    !name.trim() ||
    name !== name.trim() ||
    name.length > 100 ||
    // eslint-disable-next-line no-control-regex -- Windows 文件名禁用控制字符
    /[<>:"/\\|?*\u0000-\u001f]/u.test(name) ||
    /[ .]$/.test(name)
  )
    fail("产品名须为合法的 Windows 显示名称。");
  if (
    !pkg ||
    !/^[a-z][a-z0-9]*(?:-[a-z0-9]+)*$/.test(pkg) ||
    pkg.length > 64 ||
    /^(con|prn|aux|nul|com[1-9]|lpt[1-9])$/i.test(pkg)
  )
    fail("包名使用小写字母、数字与连字符。");
  if (
    !identifier ||
    !/^(?:[a-z][a-z0-9-]*\.)+[a-z][a-z0-9-]*$/.test(identifier) ||
    identifier.length > 150 ||
    identifier === TEMPLATE_IDENTIFIER
  )
    fail("请为派生产品指定独立的反向域名标识，例如 com.example.inspector。");
  if (
    !projectExtension ||
    !/^[a-z][a-z0-9]{1,15}$/.test(projectExtension) ||
    projectExtension === "lyproj" ||
    reservedExtensions.includes(projectExtension)
  )
    fail(
      "请为派生产品指定独立的项目包扩展名：小写字母开头，2–16 个小写字母或数字，不带点，例如 qaproj。",
    );
  if (
    !urlScheme ||
    !/^[a-z][a-z0-9+.-]*$/.test(urlScheme) ||
    urlScheme.length < 2 ||
    urlScheme.length > 150 ||
    urlScheme === TEMPLATE_URL_SCHEME ||
    reservedSchemes.includes(urlScheme) ||
    urlScheme.startsWith("ms-") ||
    urlScheme.startsWith("microsoft")
  )
    fail(
      "请为派生产品指定独立的协议链接 scheme：小写字母开头，由小写字母、数字、+、-、. 组成，不能沿用模板或系统保留的 scheme，例如 com.example.inspector。",
    );
}

export function cargoPackageName(toml) {
  const section = toml
    .split(/(?=^\[)/m)
    .find((block) => block.split(/\r?\n/, 1)[0] === "[package]");
  const name = section && /^name\s*=\s*"([^"]+)"/m.exec(section)?.[1];
  if (!name) fail("未找到 Cargo.toml 的 [package] 名称。");
  return name;
}

export function renamePackage(text, table, oldName, newName) {
  const start = table === "package" ? "[package]" : "[[package]]";
  const blocks = text.split(/(?=^\[)/m);
  const sections = blocks.filter((b) => b.split(/\r?\n/, 1)[0] === start);
  const nameOf = (s) => /^name\s*=\s*"([^"]+)"/m.exec(s)?.[1];
  const sourceOf = (s) => /^source\s*=/m.test(s);
  if (oldName !== newName && sections.some((s) => nameOf(s) === newName))
    fail("新包名已被 Cargo 依赖占用：" + newName);
  const local = sections.filter((s) => nameOf(s) === oldName && !sourceOf(s));
  if (local.length !== 1) fail("无法唯一定位 Cargo 包：" + oldName);
  return blocks
    .map((s) =>
      s === local[0]
        ? s.replace(/^(name\s*=\s*)"[^"]+"/m, '$1"' + newName + '"')
        : s,
    )
    .join("");
}

const json = (text, update) => {
  const data = JSON.parse(text);
  update(data);
  return JSON.stringify(data, null, 2) + "\n";
};

// cargoName 为同一修订中 Cargo.toml 的 [package] 名称，改写 Cargo.lock 时必填。
export function transformIdentityFile(relative, text, identity, cargoName) {
  const {
    name,
    package: pkg,
    identifier,
    projectExtension,
    urlScheme,
  } = identity;
  switch (relative) {
    case "package.json":
      return json(text, (p) => {
        p.name = pkg;
      });
    case "src-tauri/Cargo.toml":
      return renamePackage(
        text,
        "package",
        cargoName ?? cargoPackageName(text),
        pkg,
      );
    case "src-tauri/Cargo.lock":
      if (!cargoName) fail("改写 Cargo.lock 需要原 Cargo 包名。");
      return renamePackage(text, "lock", cargoName, pkg);
    case "src-tauri/tauri.conf.json":
      return json(text, (c) => {
        const main = c.app?.windows?.find((w) => w.label === "main");
        if (!main) fail("未找到 Tauri 主窗口。");
        const association = c.bundle?.fileAssociations?.[0];
        if (!association)
          fail("未找到项目包文件关联 bundle.fileAssociations。");
        c.productName = name;
        c.identifier = identifier;
        main.title = name;
        association.ext = [projectExtension];
        association.name = identifier + ".project";
        association.description = name + " 项目包";
        const link = c.plugins?.["deep-link"];
        if (link) {
          const desktop =
            link.desktop &&
            typeof link.desktop === "object" &&
            !Array.isArray(link.desktop)
              ? link.desktop
              : {};
          link.desktop = { ...desktop, schemes: [urlScheme] };
        }
      });
    case "index.html": {
      if ([...text.matchAll(/<title>[^<]*<\/title>/gi)].length !== 1)
        fail("无法唯一定位网页标题。");
      return text.replace(
        /<title>[^<]*<\/title>/i,
        () => "<title>" + name.replaceAll("&", "&amp;") + "</title>",
      );
    }
    default:
      return fail("不是产品身份文件：" + relative);
  }
}

// 从产品文件读出身份，用于尚无血缘记录的已派生产品。
export function readIdentity(read) {
  const pkg = JSON.parse(read("package.json")).name;
  const conf = JSON.parse(read("src-tauri/tauri.conf.json"));
  return {
    name: conf.productName,
    package: pkg,
    identifier: conf.identifier,
    projectExtension: conf.bundle?.fileAssociations?.[0]?.ext?.[0],
    urlScheme: conf.plugins?.["deep-link"]?.desktop?.schemes?.[0],
  };
}

export function lineageRecord(existing, identity, icon, fields = {}) {
  return {
    repository: existing?.repository ?? TEMPLATE_REPOSITORY,
    derivedFrom: existing?.derivedFrom ?? { commit: null, tree: null },
    syncedTo: existing?.syncedTo ?? null,
    ...fields,
    identity: {
      name: identity.name,
      package: identity.package,
      identifier: identity.identifier,
      projectExtension: identity.projectExtension,
      urlScheme: identity.urlScheme,
      icon,
    },
  };
}

export const formatLineage = (record) => JSON.stringify(record, null, 2) + "\n";
