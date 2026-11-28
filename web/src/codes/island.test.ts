import { afterEach, describe, expect, it, vi } from "vitest";
import type { View } from "./island";
import { browserPage, define, FILE, LETTING_GO, ready, written } from "./island";

const CODES = ["7KQ2M-XH9TD-4RWBN-C8PJ-F6Y3", "0ABCD-EFGHJ-KMNPQ-RSTV-WXYZ"];

/** A `<tetsu-codes>` as the page renders it, with its buttons hidden, and a page that records what it is asked. */
function island(codes: readonly string[] = CODES) {
  const document = window.document.implementation.createHTMLDocument("test");
  const items = codes.map((code) => `<li> ${code} </li>`).join("");
  document.body.innerHTML =
    `<tetsu-codes><ol data-codes>${items}</ol><div data-actions hidden>` +
    '<button type="button" data-action="download">Download</button>' +
    '<button type="button" data-action="copy"><span>Copy</span></button>' +
    '<button type="button" data-action="print">Print</button>' +
    '<button type="button">Other</button><p data-said></p></div></tetsu-codes>';
  const host = document.querySelector("tetsu-codes") as HTMLElement;
  const page = {
    save: vi.fn<(name: string, text: string) => void>(),
    copy: vi.fn<(text: string) => Promise<void>>(() => Promise.resolve()),
    print: vi.fn<() => void>(),
  };
  const press = (selector: string) => {
    (host.querySelector(selector) as HTMLElement).click();
  };
  const said = () => host.querySelector("[data-said]")?.textContent;
  const hidden = () => (host.querySelector("[data-actions]") as HTMLElement).hidden;
  return { host, page, press, said, hidden };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe("written", () => {
  it("holds a title, one code a line, and what to do with them", () => {
    expect(written(CODES)).toBe(
      "Tetsu recovery codes\n\n7KQ2M-XH9TD-4RWBN-C8PJ-F6Y3\n0ABCD-EFGHJ-KMNPQ-RSTV-WXYZ\n\n" +
        "Each code works once. Keep them where only you can reach them.\n",
    );
  });
});

describe("a codes island", () => {
  it("shows its buttons once ready", () => {
    const { host, page, hidden } = island();
    expect(hidden()).toBe(true);
    ready(host, page);
    expect(hidden()).toBe(false);
  });

  it("downloads the codes as one file, and says so", () => {
    const { host, page, press, said } = island();
    ready(host, page);
    press('[data-action="download"]');
    expect(page.save).toHaveBeenCalledExactlyOnceWith(FILE, written(CODES));
    expect(FILE).toBe("tetsu-recovery-codes.txt");
    expect(said()).toBe("Downloaded.");
  });

  it("copies the codes from a press anywhere in its button, and says so once copied", async () => {
    const { host, page, press, said } = island();
    ready(host, page);
    press('[data-action="copy"] span');
    expect(page.copy).toHaveBeenCalledExactlyOnceWith(written(CODES));
    await Promise.resolve();
    expect(said()).toBe("Copied.");
  });

  it("says how to copy by hand when the clipboard refuses", async () => {
    const { host, page, press, said } = island();
    page.copy.mockRejectedValue(new Error("denied"));
    ready(host, page);
    press('[data-action="copy"]');
    await Promise.resolve();
    await Promise.resolve();
    expect(said()).toBe("Couldn't copy. Select the codes and copy them instead.");
  });
});

describe("a codes island's other presses, and what it needs", () => {
  it("prints, and does nothing for a press elsewhere", () => {
    const { host, page, press, said } = island();
    ready(host, page);
    press("button:not([data-action])");
    host.querySelector("[data-actions]")?.dispatchEvent(new Event("click"));
    const text = document.createTextNode("codes");
    host.querySelector("[data-actions]")?.append(text);
    text.dispatchEvent(new Event("click", { bubbles: true }));
    expect(page.print).not.toHaveBeenCalled();
    press('[data-action="print"]');
    expect(page.print).toHaveBeenCalledOnce();
    expect(page.save).not.toHaveBeenCalled();
    expect(page.copy).not.toHaveBeenCalled();
    expect(said()).toBe("");
  });

  it("stays hidden with no codes to work from, or no buttons or status to show", () => {
    const empty = island([]);
    ready(empty.host, empty.page);
    expect(empty.hidden()).toBe(true);
    const quiet = island();
    quiet.host.querySelector("[data-said]")?.remove();
    ready(quiet.host, quiet.page);
    expect(quiet.hidden()).toBe(true);
    const bare = island();
    bare.host.querySelector("[data-actions]")?.remove();
    bare.host.insertAdjacentHTML("beforeend", "<p data-said></p>");
    expect(() => {
      ready(bare.host, bare.page);
    }).not.toThrow();
  });

  it("registers <tetsu-codes>, readying each one connected", () => {
    const { page } = island();
    define(window.customElements, page);
    const host = document.createElement("tetsu-codes");
    host.innerHTML =
      '<ol data-codes><li>A</li></ol><div data-actions hidden><button data-action="print"></button><p data-said></p></div>';
    document.body.append(host);
    expect((host.querySelector("[data-actions]") as HTMLElement).hidden).toBe(false);
    host.remove();
  });
});

describe("the browser's page", () => {
  it("downloads a file made in the page, then lets its address go", () => {
    const create = vi.fn(() => "blob:tetsu/1");
    const revoke = vi.fn();
    const clicked: { href: string; download: string }[] = [];
    vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(function (this: HTMLAnchorElement) {
      clicked.push({ href: this.href, download: this.download });
    });
    const later: { run: () => void; ms: number }[] = [];
    const setTimeout = (run: () => void, ms: number) => {
      later.push({ run, ms });
    };
    const view = {
      document,
      URL: { createObjectURL: create, revokeObjectURL: revoke },
      setTimeout,
    } as unknown as View;
    browserPage(view).save(FILE, "codes");
    expect(clicked).toEqual([{ href: "blob:tetsu/1", download: FILE }]);
    expect(revoke).not.toHaveBeenCalled();
    expect(later.map((wait) => wait.ms)).toEqual([LETTING_GO]);
    expect(LETTING_GO).toBe(60_000);
    later[0]?.run();
    const blob = (create.mock.calls[0] as unknown as [Blob])[0];
    expect(blob.type).toBe("text/plain");
    expect(blob.size).toBe(5);
    expect(revoke).toHaveBeenCalledExactlyOnceWith("blob:tetsu/1");
  });

  it("copies to the clipboard and prints through the window", async () => {
    const writeText = vi.fn(() => Promise.resolve());
    const print = vi.fn();
    const view = { navigator: { clipboard: { writeText } }, print } as unknown as View;
    const page = browserPage(view);
    await page.copy("codes");
    expect(writeText).toHaveBeenCalledExactlyOnceWith("codes");
    page.print();
    expect(print).toHaveBeenCalledOnce();
  });

  it("refuses to copy, rather than throwing, where the window has no clipboard", async () => {
    const view = { navigator: {} } as unknown as View;
    await expect(browserPage(view).copy("codes")).rejects.toThrow();
  });
});
