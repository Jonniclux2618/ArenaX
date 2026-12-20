/**
 * TEMPORARY local verification config (not committed).
 *
 * Upstream jest config declares a projects entry whose testPathIgnorePatterns
 * include a double-star glob segment; jest compiles those patterns as regular
 * expressions, where a bare double star is invalid, so every jest invocation
 * aborts before discovering a suite. This override mirrors the jsdom project
 * settings with regex-safe ignore patterns so the new suites can run locally.
 */
module.exports = {
  rootDir: __dirname,
  testEnvironment: "jest-environment-jsdom",
  setupFilesAfterEnv: ["<rootDir>/jest.setup.ts"],
  testMatch: [
    "<rootDir>/src/**/*.test.ts",
    "<rootDir>/src/**/*.test.tsx",
  ],
  testPathIgnorePatterns: [
    "<rootDir>/node_modules/",
    "<rootDir>/e2e/",
    "<rootDir>/.next/",
    "<rootDir>/src/analytics/__fixtures__/",
    "<rootDir>/src/analytics/fixtures/",
    "<rootDir>/src/errors/__fixtures__/",
    "<rootDir>/src/errors/fixtures/",
    "<rootDir>/__fixtures__/",
    "\\.ssr\\.test\\.",
  ],
  moduleNameMapper: {
    "^@/(.*)$": "<rootDir>/src/$1",
    "\\.(css|less|scss|sass)$": "<rootDir>/__mocks__/styleMock.js",
    "\\.(jpg|jpeg|png|gif|svg|webp)$": "<rootDir>/__mocks__/fileMock.js",
  },
  transform: {
    "^.+\\.(js|jsx|ts|tsx)$": ["babel-jest", { configFile: "./babel-jest.config.js" }],
  },
  transformIgnorePatterns: [
    "/node_modules/(?!(?:react-dnd|react-dnd-html5-backend|dnd-core)/|@react-dnd/)",
  ],
  testEnvironmentOptions: {
    customExportConditions: ["node", "node-addons"],
    url: "http://localhost/",
  },
  globals: { NODE_OPTIONS: "--unhandled-rejections=warn" },
};
