// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { defineConfig } from "vite";
import tailwindcss from "@tailwindcss/vite";
import vue from "@vitejs/plugin-vue";
import { CROSS_ORIGIN_ISOLATION_HEADERS } from "./src/cross_origin_isolation.ts";
import { deployedCommitOf } from "./src/ui/deployed_commit.ts";
import { emitFontLicences } from "./tools/font_licences.ts";

export default defineConfig({
  plugins: [vue(), tailwindcss(), emitFontLicences()],
  define: { "import.meta.env.DEPLOYED_COMMIT": JSON.stringify(deployedCommitOf(process.env.DEPLOYED_COMMIT) ?? null) },
  worker: { format: "es" },
  server: { fs: { allow: [".", "../website/public"] }, headers: CROSS_ORIGIN_ISOLATION_HEADERS },
  build: {
    target: "es2022",
    sourcemap: false,
  },
});
