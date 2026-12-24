import { defineConfig } from "vite";

export default defineConfig({
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  build: {
    target: "chrome120",
    rollupOptions: { input: ["index.html", "motor.html"] },
    chunkSizeWarningLimit: 1500,
  },
});
