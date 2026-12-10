import { describe, expect, it } from "vitest";
import { isEditableTarget } from "./keyboard";

const el = (html: string) => {
  const d = document.createElement("div");
  d.innerHTML = html;
  return d.firstElementChild;
};

describe("isEditableTarget", () => {
  it.each(["<input>", "<input type='range'>", "<textarea></textarea>", "<select></select>", "<div contenteditable='true'></div>", "<div contenteditable></div>"])(
    "true: %s",
    (html) => expect(isEditableTarget(el(html))).toBe(true),
  );
  it.each(["<button></button>", "<div></div>", "<div contenteditable='false'></div>"])("false: %s", (html) =>
    expect(isEditableTarget(el(html))).toBe(false),
  );
  it("null и не-элементы", () => {
    expect(isEditableTarget(null)).toBe(false);
    expect(isEditableTarget(window)).toBe(false);
  });
});
