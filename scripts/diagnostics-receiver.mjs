import { createHash, randomBytes } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import path from "node:path";
import { parseArgs } from "node:util";

const { values } = parseArgs({
  options: {
    port: { type: "string", default: "8787" },
    dir: { type: "string", default: "diagnostics-received" },
    token: { type: "string" },
    fail: { type: "string", default: "0" },
    "max-bytes": { type: "string", default: String(32 * 1024 * 1024) },
    help: { type: "boolean" },
  },
});
if (values.help) {
  console.log(
    "node scripts/diagnostics-receiver.mjs [--port 8787] [--dir diagnostics-received] [--token <令牌>] [--fail <次数>] [--max-bytes <字节>]",
  );
  process.exit(0);
}

const port = Number(values.port);
const dir = path.resolve(values.dir);
const maxBytes = Number(values["max-bytes"]);
let failuresLeft = Number(values.fail);
const receipts = new Map();

const reply = (response, status, body) => {
  response.writeHead(status, { "Content-Type": "application/json" });
  response.end(JSON.stringify(body));
};

function parts(body, contentType) {
  const boundary = /boundary=(?:"([^"]+)"|([^;]+))/i.exec(contentType ?? "");
  if (!boundary) return null;
  const delimiter = Buffer.from("--" + (boundary[1] ?? boundary[2]).trim());
  const found = {};
  let at = body.indexOf(delimiter);
  while (at >= 0) {
    at += delimiter.length;
    if (body.subarray(at, at + 2).toString() === "--") break;
    const headEnd = body.indexOf("\r\n\r\n", at);
    const next = body.indexOf(
      Buffer.concat([Buffer.from("\r\n"), delimiter]),
      headEnd,
    );
    if (headEnd < 0 || next < 0) return null;
    const head = body.subarray(at + 2, headEnd).toString();
    const name = /name="([^"]+)"/.exec(head)?.[1];
    if (name) found[name] = body.subarray(headEnd + 4, next);
    at = body.indexOf(delimiter, next);
  }
  return found;
}

const server = createServer((request, response) => {
  if (request.method !== "POST")
    return reply(response, 405, { message: "只接受 POST" });
  if (
    values.token &&
    request.headers.authorization !== "Bearer " + values.token
  )
    return reply(response, 401, { message: "令牌无效" });
  const chunks = [];
  let size = 0;
  request.on("data", (chunk) => {
    size += chunk.length;
    if (size <= maxBytes + 1024 * 1024) chunks.push(chunk);
  });
  request.on("end", () => {
    if (size > maxBytes + 1024 * 1024)
      return reply(response, 413, { message: "诊断包过大" });
    if (failuresLeft > 0) {
      failuresLeft--;
      console.log("按 --fail 模拟服务暂时不可用（503）");
      return reply(response, 503, { message: "模拟的临时故障" });
    }
    const form = parts(Buffer.concat(chunks), request.headers["content-type"]);
    if (!form?.metadata || !form.bundle)
      return reply(response, 400, { message: "缺少 metadata 或 bundle" });
    let metadata;
    try {
      metadata = JSON.parse(form.metadata.toString("utf8"));
    } catch {
      return reply(response, 400, { message: "metadata 不是 JSON" });
    }
    if (metadata.format !== "ly-desktop-diagnostics-upload")
      return reply(response, 400, { message: "未知的 metadata.format" });
    const digest = createHash("sha256").update(form.bundle).digest("hex");
    if (
      form.bundle.length !== metadata.bundle?.bytes ||
      digest !== metadata.bundle?.sha256
    )
      return reply(response, 422, { message: "诊断包与 metadata 不符" });
    const key = request.headers["idempotency-key"] ?? metadata.uploadId;
    let receipt = receipts.get(key);
    if (!receipt) {
      receipt =
        "R-" +
        new Date().toISOString().slice(0, 10).replaceAll("-", "") +
        "-" +
        randomBytes(3).toString("hex").toUpperCase();
      receipts.set(key, receipt);
      const target = path.join(dir, receipt);
      mkdirSync(target, { recursive: true });
      writeFileSync(path.join(target, "bundle.zip"), form.bundle);
      writeFileSync(
        path.join(target, "metadata.json"),
        JSON.stringify(metadata, null, 2) + "\n",
      );
      console.log(
        `收到诊断包 ${receipt}：${metadata.app?.name} ${metadata.app?.version}，${form.bundle.length} 字节，触发方式 ${metadata.trigger}，保存在 ${target}`,
      );
    } else console.log(`重复提交 ${key}，返回已有回执 ${receipt}`);
    reply(response, 201, { receipt });
  });
});

server.listen(port, "127.0.0.1", () => {
  console.log(
    `诊断包接收端已启动：http://127.0.0.1:${port}/diagnostics，保存到 ${dir}`,
  );
});
