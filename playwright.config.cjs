const { defineConfig } = require("@playwright/test");
module.exports = defineConfig({
  testMatch: "browser.spec.cjs",
  workers: 1,
  use: {
    baseURL: "http://127.0.0.1:8755",
    launchOptions: process.env.LOCAL_CHROME ? { channel: "chrome" } : {},
  },
  webServer:{command:"./target/debug/thermal-watch",url:"http://127.0.0.1:8755/",env:{THERMAL_DB:"test-"+Date.now()+".db"}}
});