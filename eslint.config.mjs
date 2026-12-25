import js from "@eslint/js";
import globals from "globals";

export default [
  { ignores: [".local/**", "node_modules/**"] },
  js.configs.recommended,
  {
    files: ["scripts/**/*.mjs", "eslint.config.mjs"],
    languageOptions: {
      ecmaVersion: 2022,
      sourceType: "module",
      globals: globals.nodeBuiltin,
    },
  },
];
