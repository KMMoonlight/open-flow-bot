import { defineConfig, type Connect, type Plugin } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import { fileURLToPath, URL } from "node:url";

function adminEntry(gateway: boolean): Plugin {
  const middleware: Connect.NextHandleFunction = (req, res, next) => {
    const pathname = req.url?.split("?")[0] ?? "";
    if (!req.headers.accept?.includes("text/html")) return next();
    if (pathname === "/admin" || pathname.startsWith("/admin/")) {
      req.url = "/admin/index.html";
    } else if (gateway && !pathname.startsWith("/v1/") && pathname !== "/openapi.json" && !pathname.startsWith("/assets/")) {
      res.writeHead(302, { Location: "/admin/" });
      return res.end();
    }
    next();
  };
  return {
    name: "admin-entry",
    configureServer(server) { server.middlewares.use(middleware); },
    configurePreviewServer(server) { server.middlewares.use(middleware); },
  };
}

export default defineConfig(({ mode }) => {
  const desktop = mode === "desktop";
  const fixture = mode === "fixture";
  const gateway = !desktop && !fixture;
  const entry: Plugin = {
    name: "desktop-entry",
    transformIndexHtml: {
      order: "pre",
      handler: html => html
        .replace("/src/workspace/main.tsx", "/src/desktop/main.tsx")
        .replace(/<link rel="icon"[^>]+>/, ""),
    },
  };
  return {
    plugins: [desktop ? entry : adminEntry(gateway), react(), tailwindcss()],
    resolve: { alias: { "@": fileURLToPath(new URL("./src", import.meta.url)) } },
    build: {
      outDir: desktop ? "dist-desktop" : fixture ? "dist-fixture" : "dist",
      copyPublicDir: fixture,
      rolldownOptions: {
        input: {
          ...(!gateway && { workspace: fileURLToPath(new URL("./index.html", import.meta.url)) }),
          ...(!desktop && { admin: fileURLToPath(new URL("./admin/index.html", import.meta.url)) }),
        },
      },
    },
    server: {
      port: 5173,
      proxy: desktop ? undefined : { "/v1": { target: process.env.VITE_API_PROXY ?? "http://127.0.0.1:8080", changeOrigin: true, ws: true } },
    },
  };
});
