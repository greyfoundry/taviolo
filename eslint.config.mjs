import js from "@eslint/js";
import globals from "globals";

export default [
  { ignores: [".local/**", "**/node_modules/**", "docs/dist/**", "docs/.astro/**", "**/test-results/**", "**/playwright-report/**"] },
  js.configs.recommended,
  {
    files: ["scripts/**/*.mjs", "docs/**/*.mjs", "clients/web/**/*.mjs", "eslint.config.mjs"],
    languageOptions: {
      ecmaVersion: 2022,
      sourceType: "module",
      globals: globals.nodeBuiltin,
    },
  },
  {
    files: ["clients/web/app.mjs", "clients/web/queue-client.mjs", "clients/web/tests/*.spec.mjs"],
    languageOptions: { globals: globals.browser },
  },
];
