import assert from "node:assert/strict";
import test from "node:test";
import { chromium } from "playwright-core";
import { createServer } from "vite";

test("tables remain reachable and only same-view redraws retain scroll", async (t) => {
  const server = await createServer({ configFile: false, server: { host: "127.0.0.1", hmr: false, watch: null } });
  await server.listen();
  t.after(() => server.close());
  const browser = await chromium.launch({ channel: process.env.BROWSER_CHANNEL || "msedge" });
  t.after(() => browser.close());
  const page = await browser.newPage({ viewport: { width: 400, height: 520 } });
  const errors = [];
  page.on("pageerror", error => errors.push(error.message));
  page.setDefaultTimeout(15000);
  await page.goto(server.resolvedUrls.local[0] + "tests/scroll.html");
  const content = page.locator(".content");
  const position = () => content.evaluate(el => el.scrollTop);
  async function redraw(action) {
    const old = await content.elementHandle();
    await action();
    await old.waitForElementState("hidden");
  }
  async function checkLastRow(expected) {
    await content.evaluate(el => { el.scrollTop = el.scrollHeight; });
    const last = content.locator("tbody tr:last-child");
    assert.equal(await last.locator("td").first().textContent(), expected);
    const visible = await last.evaluate(row => new Promise(resolve => {
      const observer = new IntersectionObserver(([entry]) => {
        observer.disconnect();
        resolve(entry.intersectionRatio);
      });
      observer.observe(row);
    }));
    assert.ok(visible > 0.99, "last row must be visible without clipping");
  }

  await page.click('[data-tab="daily"]');
  await redraw(() => page.click('[data-preset="all"]'));
  await checkLastRow("2026-01-01");
  await content.evaluate(el => { el.scrollTop = 350; });
  assert.equal(await position(), 350);
  await redraw(() => page.evaluate(() => window.notifyRefresh()));
  assert.equal(await position(), 350, "automatic refresh");
  await redraw(() => page.click("#btn-refresh"));
  assert.equal(await position(), 350, "manual refresh started");
  await content.evaluate(el => { el.scrollTop = 480; });
  await redraw(() => page.evaluate(() => window.finishRefresh()));
  assert.equal(await position(), 480, "scrolling during refresh");
  await redraw(() => page.selectOption("#filter-host", "demo"));
  assert.equal(await position(), 0, "host filter");
  for (const selector of ['[data-agent="codex"]', '[data-preset="30d"]', '[data-tab="hourly"]']) {
    await content.evaluate(el => { el.scrollTop = 200; });
    await redraw(() => page.click(selector));
    assert.equal(await position(), 0, selector);
  }
  await checkLastRow("23:00 – 23:59");
  await page.click('[data-tab="agents"]');
  await checkLastRow("demo-59");
  assert.deepEqual(errors, []);
});
