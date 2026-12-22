const { test, expect } = require("@playwright/test");
test("live Linux CPU history and simulation", async ({ page }) => {
  await page.goto("/");
  await expect(page.getByLabel("History chart")).toBeVisible({
    timeout: 20000,
  });
  const readings = await (await page.request.get("/api/history")).json();
  expect(
    readings.some((r) => r.cpu !== null && r.cpu >= 0 && r.cpu <= 100),
  ).toBe(true);
  await page.getByLabel("Minimum duty").fill("45");
  await expect(page.getByText(/simulated fan runs at 76%/)).toBeVisible();
  await page.screenshot({ path: "preview.png", fullPage: true });
  await page.setViewportSize({ width: 390, height: 844 });
  expect(
    await page.evaluate(() => document.documentElement.scrollWidth),
  ).toBeLessThanOrEqual(390);
  const download = page.waitForEvent("download");
  await page.getByText("Export").click();
  expect((await download).suggestedFilename()).toBe("telemetry.json");
});
test("hot readings trigger a warning and changing the threshold clears it", async ({
  page,
}) => {
  await page.route("**/api/history**", (route) =>
    route.fulfill({
      json: [0, 1, 2].map((i) => ({
        at: Date.now() / 1000 - 6 + i * 3,
        cpu: 42,
        temp: 90,
        gpu: null,
        gpu_temp: null,
        rpm: null,
        mhz: 2200,
      })),
    }),
  );
  await page.goto("/");
  await expect(page.getByRole("status")).toHaveText(
    "Sustained high temperature",
  );
  await page.getByLabel("Alert threshold").fill("95");
  await expect(page.getByRole("status")).toHaveText("No sustained alert");
});

test("alternating hot devices do not imply sustained heat on either one",async({page})=>{
  await page.route("**/api/history**",route=>route.fulfill({json:[0,1,2].map(i=>({
    at:Date.now()/1000-6+3*i,cpu:40,temp:i===1?40:95,gpu:null,gpu_temp:i===1?98:60,rpm:null,mhz:2600
  }))}));
  await page.goto("/");
  await expect(page.getByRole("status")).toHaveText("No sustained alert");
  await expect(page.getByText(/Sensor availability · 4/)).toBeVisible();
});