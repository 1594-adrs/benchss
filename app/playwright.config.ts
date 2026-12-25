import { defineConfig } from "@playwright/test";

export default defineConfig({
  testDir: "tests",
  use: { baseURL: "http://localhost:4723", channel: "chrome" },
  webServer: { command: "npx vite preview --port 4723 --strictPort", url: "http://localhost:4723", reuseExistingServer: false },
});
