import { expect, it } from "vitest";

it("registers the codes island with the browser's own registry", async () => {
  await import("./main");
  expect(customElements.get("tetsu-codes")).toBeDefined();
});
