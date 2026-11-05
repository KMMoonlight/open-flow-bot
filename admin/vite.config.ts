import { defineConfig, type Plugin } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import { fileURLToPath, URL } from "node:url";

// Both apps have their own HTML entry and client router. API traffic stays
// same-origin; the admin fallback must never serve the user application's HTML.
function adminEntry(): Plugin {
  const middleware = (req: { url?: string; headers: { accept?: string } }, _res: unknown, next: () => void) => {
    const pathname = req.url?.split("?")[0] ?? "";
    if ((pathname === "/admin" || pathname.startsWith("/admin/")) && req.headers.accept?.includes("text/html")) {
      req.url = "/admin/index.html";
    }
    next();
  };
  return {
    name: "admin-entry",
    configureServer(server) { server.middlewares.use(middleware); },
    configurePreviewServer(server) { server.middlewares.use(middleware); },
  };
}

export default defineConfig({
  plugins: [adminEntry(), react(), tailwindcss()],
  resolve: { alias: { "@": fileURLToPath(new URL("./src", import.meta.url)) } },
  build: {
    rolldownOptions: {
      input: {
        workspace: fileURLToPath(new URL("./index.html", import.meta.url)),
        admin: fileURLToPath(new URL("./admin/index.html", import.meta.url)),
      },
    },
  },
  server: {
    port: 5173,
    proxy: { "/v1": { target: process.env.VITE_API_PROXY ?? "http://127.0.0.1:8080", changeOrigin: true, ws: true } },
  },
});
