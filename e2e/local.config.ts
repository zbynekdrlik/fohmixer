import base from "./playwright.config";
const names = "MAP *.e2e.test 127.0.0.1";
const projects = base.projects!.map((p) => ({
  ...p,
  use:
    p.name === "chromium"
      ? { ...p.use, launchOptions: { args: ["--ignore-certificate-errors", `--host-resolver-rules=${names}`] } }
      : { ...p.use, proxy: { server: "http://127.0.0.1:23199", bypass: "127.0.0.1,localhost" } },
}));
export default { ...base, projects, testDir: "./tests", reporter: [["list"]], use: { ...base.use, ignoreHTTPSErrors: true } };
