import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const srcDir = fileURLToPath(new URL("../src/", import.meta.url));
const ALLOWED_WIDTHS = new Set([380, 639, 640, 768, 1023, 1024, 1280, 1440]);
const issues = [];
let filesChecked = 0;

function report(file, line, message) {
  issues.push(`src/${file}:${line} ${message}`);
}

for (const file of readdirSync(srcDir, { recursive: true })) {
  if (!/\.(?:tsx?|css)$/.test(file) || /\.test\.|\.d\.ts$|^api-types[/\\]/.test(file)) continue;
  filesChecked++;
  const content = readFileSync(join(srcDir, file), "utf8");
  const lines = content.split("\n");
  const isTokenFile = file === "index.css" || file === "components/BrandMark.tsx";
  const isCss = file.endsWith(".css");

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    const lineNo = i + 1;

    if (/\btransition-all\b/.test(line)) {
      report(file, lineNo, "禁止使用 transition-all，请显式指定过渡属性。");
    }

    if (/\bSparkles\b/.test(line) && /lucide-react/.test(content)) {
      report(file, lineNo, "禁止使用 Sparkles 图标。");
    }

    if (!isTokenFile) {
      if (/(?:^|[^&\w-])#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})\b/.test(line)) {
        const isUrlHash = /https?:\/\/|#L\d+|#[a-z-]+/i.test(line) && !/:\s*#[0-9a-fA-F]{3,8}\b/.test(line);
        if (!isUrlHash && /(?:color|background|border|fill|stroke|shadow|stop-color|accent|#[0-9a-fA-F]{6})/i.test(line)) {
          report(file, lineNo, "发现硬编码 Hex 色值，请改用 index.css 语义变量。");
        }
      }
      if (/\brgba?\s*\(/.test(line)) {
        report(file, lineNo, "发现硬编码 rgb()/rgba() 色值，请改用语义变量或 color-mix()。");
      }
    }

    if (isCss && /@media\b/.test(line)) {
      for (const match of line.matchAll(/(?:min|max)-width\s*:\s*(\d+)px/g)) {
        const px = Number(match[1]);
        if (!ALLOWED_WIDTHS.has(px)) {
          report(file, lineNo, `发现非标准宽度断点 ${px}px，请收敛至 639/640/768/1023/1024/1280/1440px。`);
        }
      }
    }
  }

  if (isCss) {
    const coarseBlock = /@media\s*\(\s*pointer\s*:\s*coarse\s*\)\s*\{([^}]*(?:\{[^}]*\}[^}]*)*)\}/g;
    for (const match of content.matchAll(coarseBlock)) {
      const body = match[1];
      if (/(?:grid-template-columns|flex-direction\s*:\s*column|width\s*:\s*100%)/.test(body)) {
        const lineNo = content.slice(0, match.index).split("\n").length;
        report(file, lineNo, "禁止在仅 (pointer: coarse) 规则中混入布局折行或宽度样式，请拆分为宽度媒体查询。");
      }
    }
  }
}

if (issues.length > 0) {
  for (const issue of issues) console.error(issue);
  process.exit(1);
}

console.log(`Checked ${filesChecked} style and source files.`);
