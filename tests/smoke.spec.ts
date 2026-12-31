import { test, expect } from "@playwright/test";

test("all 18 modules render with zero console or page errors", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(`pageerror: ${e.message}`));
  page.on("console", (msg) => {
    if (msg.type() === "error") errors.push(`console.error: ${msg.text()}`);
  });

  await page.goto("/");
  await expect(page.locator("body")).toContainText("工作总览");

  // Walk every nav item & sub-tab in real Chromium
  const navCount = await page.evaluate(() => {
    const w = window as unknown as {
      NAV_SECTIONS: Array<{ items: Array<{ id: string; subs: string[] }> }>;
      go: (id: string, sub: string) => void;
    };
    let count = 0;
    for (const sec of w.NAV_SECTIONS) {
      for (const item of sec.items) {
        for (const sub of item.subs) {
          w.go(item.id, sub);
          count++;
        }
      }
    }
    return count;
  });

  expect(navCount).toBeGreaterThanOrEqual(70);
  expect(errors).toEqual([]);
});
