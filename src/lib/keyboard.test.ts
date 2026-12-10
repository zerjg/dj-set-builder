import { describe, expect, it } from "vitest";
import { isEditableTarget } from "./keyboard";

const el = (html: string) => {
  const d = document.createElement("div");
  d.innerHTML = html;
  return d.firstElementChild;
};

describe("isEditableTarget", () => {
  it.each([
    "<textarea></textarea>",
    "<select></select>",
    "<div contenteditable='true'></div>",
    "<div contenteditable></div>",
  ])("true: %s", (html) => expect(isEditableTarget(el(html))).toBe(true));

  it.each(["text", "search", "email", "password", "url", "tel", "number", "date", "time", "datetime-local", "month", "week", "foo"])(
    "true: input type=%s",
    (type) => expect(isEditableTarget(el(`<input type='${type}'>`))).toBe(true),
  );
  it("true: input без type", () => expect(isEditableTarget(el("<input>"))).toBe(true));

  it.each(["range", "checkbox", "radio", "button", "submit", "reset", "color", "file", "image", "RANGE"])(
    "false: input type=%s",
    (type) => expect(isEditableTarget(el(`<input type='${type}'>`))).toBe(false),
  );

  it.each(["<button></button>", "<div></div>", "<div contenteditable='false'></div>"])("false: %s", (html) =>
    expect(isEditableTarget(el(html))).toBe(false),
  );
  it("null и не-элементы", () => {
    expect(isEditableTarget(null)).toBe(false);
    expect(isEditableTarget(window)).toBe(false);
  });
});
