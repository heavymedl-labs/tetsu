// The recovery codes island (ADR-0031, ADR-0097): <tetsu-codes> wraps the codes the page shows once, and shows its
// Download, Copy, and Print buttons only once this script runs, since each needs it. Each works from the codes in the
// page, since the server cannot read them again.

/** What the island asks of the browser, passed to `define` so tests can stand in for it. */
export interface Page {
  /** Saves `text` as a file named `name`. */
  save(name: string, text: string): void;
  /** Puts `text` on the clipboard. */
  copy(text: string): Promise<void>;
  print(): void;
}

/** The name a download takes, plain enough to search for when a person needs it. */
export const FILE = "tetsu-recovery-codes.txt";

/** The codes as a file holds them: a title, one code a line, and what to do with them. */
export function written(codes: readonly string[]): string {
  return [
    "Tetsu recovery codes",
    "",
    ...codes,
    "",
    "Each code works once. Keep them where only you can reach them.",
    "",
  ].join("\n");
}

/** Readies a `<tetsu-codes>`: shows its buttons, and answers each, saying in its status what came of it. */
export function ready(host: HTMLElement, page: Page): void {
  const codes = Array.from(host.querySelectorAll("[data-codes] li"), (item) => item.textContent.trim());
  const actions = host.querySelector<HTMLElement>("[data-actions]");
  const said = host.querySelector<HTMLElement>("[data-said]");
  if (actions === null || said === null || codes.length === 0) {
    return;
  }
  const text = written(codes);
  const say = (words: string) => {
    said.textContent = words;
  };
  actions.hidden = false;
  actions.addEventListener("click", (event) => {
    const button = event.target instanceof Element ? event.target.closest("[data-action]") : null;
    switch (button?.getAttribute("data-action")) {
      case "download":
        page.save(FILE, text);
        say("Downloaded.");
        break;
      case "copy":
        page.copy(text).then(
          () => say("Copied."),
          () => say("Couldn't copy. Select the codes and copy them instead."),
        );
        break;
      case "print":
        page.print();
        break;
    }
  });
}

/** The parts of the browser window its own saving, copying, and printing use. */
export type View = Pick<typeof globalThis, "document" | "URL" | "navigator" | "print" | "setTimeout">;

/** How long a download's address is kept, in milliseconds, so every browser has begun saving it. */
export const LETTING_GO = 60_000;

/** The browser's own saving, copying, and printing: a download of a file made in the page, the clipboard, and the
 * print dialog. */
export function browserPage(view: View): Page {
  return {
    save(name, text) {
      const link = view.document.createElement("a");
      link.href = view.URL.createObjectURL(new Blob([text], { type: "text/plain" }));
      link.download = name;
      link.click();
      // WebKit drops a download whose address goes in the same moment, so it goes a minute later.
      const href = link.href;
      view.setTimeout(() => {
        view.URL.revokeObjectURL(href);
      }, LETTING_GO);
    },
    // A page served without HTTPS has no clipboard, which then refuses as a clipboard that says no does.
    copy: async (text) => view.navigator.clipboard.writeText(text),
    print: () => {
      view.print();
    },
  };
}

/** Registers the island. The module is deferred, so it is readied as soon as it runs, for the markup already
 * parsed. */
export function define(registry: CustomElementRegistry, page: Page): void {
  registry.define(
    "tetsu-codes",
    class extends HTMLElement {
      connectedCallback(): void {
        ready(this, page);
      }
    },
  );
}
