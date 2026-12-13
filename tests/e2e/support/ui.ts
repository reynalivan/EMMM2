import { $, $$, browser, expect } from '@wdio/globals';
import type { ChainablePromiseElement } from 'webdriverio';

export function xpathText(value: string): string {
  if (!value.includes("'")) return `'${value}'`;
  if (!value.includes('"')) return `"${value}"`;
  return `concat(${value
    .split("'")
    .map((part) => `'${part}'`)
    .join(', "\'", ')})`;
}

export function buttonXpath(label: string): string {
  return `.//button[normalize-space(.)=${xpathText(label)}]`;
}

export async function clickWhenClickable(selector: string, timeout = 15_000): Promise<void> {
  const control = await $(selector);
  await control.waitForClickable({ timeout });
  await control.click();
}

export async function waitForVisibleElement(
  selector: string,
  timeout = 15_000,
  timeoutMsg = `No displayed control matches ${selector}`,
): Promise<WebdriverIO.Element> {
  let found: WebdriverIO.Element | undefined;
  await browser.waitUntil(
    async () => {
      for (const candidate of await $$(selector)) {
        if (await candidate.isDisplayed()) {
          found = candidate;
          return true;
        }
      }
      return false;
    },
    { timeout, timeoutMsg },
  );
  if (!found) {
    throw new Error(timeoutMsg);
  }
  return found;
}

export async function waitForVisibleButton(
  text: string,
  timeout = 10_000,
): Promise<WebdriverIO.Element> {
  let found: WebdriverIO.Element | undefined;
  await browser.waitUntil(
    async () => {
      for (const button of await $$('button')) {
        if ((await button.isDisplayed()) && (await button.getText()) === text) {
          found = button;
          return true;
        }
      }
      return false;
    },
    { timeout, timeoutMsg: `Visible button not found: ${text}` },
  );
  if (!found) {
    throw new Error(`Visible button not found: ${text}`);
  }
  return found;
}

export async function replaceInputText(
  control: ChainablePromiseElement,
  value: string,
  timeout = 15_000,
): Promise<void> {
  await control.waitForClickable({ timeout });
  await control.click();
  await browser.keys(['Control', 'a']);
  await browser.keys(['Backspace']);
  if (value.length > 0) {
    await browser.keys(Array.from(value));
  }
}

export async function expectWorkspaceView(view: string): Promise<void> {
  await expect(
    await $(`[data-testid="dashboard-layout"][data-workspace-view="${view}"]`),
  ).toExist();
}
