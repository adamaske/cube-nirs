import js from "@eslint/js";
import svelte from "eslint-plugin-svelte";
import globals from "globals";
import ts from "typescript-eslint";

export default ts.config(
  {
    ignores: ["dist/", "node_modules/", "src-tauri/", "app/"],
  },
  js.configs.recommended,
  ...ts.configs.recommended,
  ...svelte.configs.recommended,
  ...svelte.configs.prettier,
  {
    languageOptions: {
      globals: { ...globals.browser },
    },
  },
  {
    files: ["**/*.svelte", "**/*.svelte.ts"],
    languageOptions: {
      parserOptions: { parser: ts.parser },
    },
  },
  {
    rules: {
      "no-empty": ["error", { allowEmptyCatch: true }],
      "@typescript-eslint/no-unused-vars": [
        "error",
        { argsIgnorePattern: "^_", varsIgnorePattern: "^_", caughtErrorsIgnorePattern: "^_" },
      ],
    },
  },
  {
    // The typed IPC seam, enforced: only src/lib/ipc/ may touch invoke/listen.
    files: ["src/**/*.ts", "src/**/*.svelte", "src/**/*.svelte.ts"],
    ignores: ["src/lib/ipc/**"],
    rules: {
      "no-restricted-imports": [
        "error",
        {
          paths: [
            {
              name: "@tauri-apps/api",
              importNames: ["core", "event"],
              message: "Use lib/ipc/commands.ts and lib/ipc/events.ts.",
            },
            {
              name: "@tauri-apps/api/core",
              importNames: ["invoke"],
              message: "Use a typed wrapper from lib/ipc/commands.ts.",
            },
            {
              name: "@tauri-apps/api/event",
              importNames: ["listen", "once", "emit"],
              message: "Use listenTo(EVENTS.x, …) from lib/ipc/events.ts.",
            },
          ],
        },
      ],
    },
  }
);
