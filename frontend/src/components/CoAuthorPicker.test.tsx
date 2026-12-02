import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { SignatureInput } from "../ipc/RepoClient";
import { CoAuthorPicker } from "./CoAuthorPicker";

const authors: SignatureInput[] = [{ name: "Ada", email: "ada@example.com" }];

// jsdom does no layout: the button's rect and the popover's size are stubbed. jsdom's window is
// 1024 × 768.
let popoverHeight = 200;
const originals = {
  offsetWidth: Object.getOwnPropertyDescriptor(HTMLElement.prototype, "offsetWidth"),
  scrollHeight: Object.getOwnPropertyDescriptor(Element.prototype, "scrollHeight"),
};

beforeEach(() => {
  popoverHeight = 200;
  Object.defineProperty(HTMLElement.prototype, "offsetWidth", { configurable: true, get: () => 300 });
  Object.defineProperty(Element.prototype, "scrollHeight", { configurable: true, get: () => popoverHeight });
});

afterEach(() => {
  if (originals.offsetWidth !== undefined) Object.defineProperty(HTMLElement.prototype, "offsetWidth", originals.offsetWidth);
  if (originals.scrollHeight !== undefined) Object.defineProperty(Element.prototype, "scrollHeight", originals.scrollHeight);
  vi.restoreAllMocks();
});

function stubButton(rect: { top: number; left: number }) {
  const button = screen.getByRole("button", { name: "Add co-author" });
  vi.spyOn(button, "getBoundingClientRect").mockImplementation(
    () =>
      ({
        top: rect.top,
        bottom: rect.top + 20,
        left: rect.left,
        right: rect.left + 120,
        width: 120,
        height: 20,
        x: rect.left,
        y: rect.top,
        toJSON: () => ({}),
      }) as DOMRect,
  );
  return button;
}

function popover(): HTMLElement {
  return screen.getByRole("listbox", { name: "Recent authors" }).closest("[data-side]") as HTMLElement;
}

describe("CoAuthorPicker placement", () => {
  it("opens above the button when there is no room below", async () => {
    render(<CoAuthorPicker load={async () => authors} exclude={[]} onPick={vi.fn()} />);
    fireEvent.click(stubButton({ top: 740, left: 20 }));
    await screen.findByRole("option", { name: "Ada <ada@example.com>" });
    expect(popover()).toHaveAttribute("data-side", "above");
    expect(popover().style.top).toBe(`${740 - 4 - 200}px`);
    expect(popover().style.left).toBe("20px");
  });

  it("shifts left to stay inside the window at the right edge", async () => {
    render(<CoAuthorPicker load={async () => authors} exclude={[]} onPick={vi.fn()} />);
    fireEvent.click(stubButton({ top: 100, left: 900 }));
    await screen.findByRole("option", { name: "Ada <ada@example.com>" });
    expect(popover()).toHaveAttribute("data-side", "below");
    expect(popover().style.left).toBe(`${1024 - 300 - 4}px`);
  });

  it("re-places itself when the window resizes", async () => {
    render(<CoAuthorPicker load={async () => authors} exclude={[]} onPick={vi.fn()} />);
    const button = stubButton({ top: 740, left: 20 });
    fireEvent.click(button);
    await screen.findByRole("option", { name: "Ada <ada@example.com>" });
    expect(popover()).toHaveAttribute("data-side", "above");

    vi.mocked(button.getBoundingClientRect).mockReturnValue({
      top: 10,
      bottom: 30,
      left: 20,
      right: 140,
      width: 120,
      height: 20,
      x: 20,
      y: 10,
      toJSON: () => ({}),
    } as DOMRect);
    act(() => {
      window.dispatchEvent(new Event("resize"));
    });
    expect(popover()).toHaveAttribute("data-side", "below");
    expect(popover().style.top).toBe("34px");
  });

  it("re-measures once the authors load", async () => {
    let resolve: (value: SignatureInput[]) => void = () => {};
    const load = () =>
      new Promise<SignatureInput[]>((r) => {
        resolve = r;
      });
    render(<CoAuthorPicker load={load} exclude={[]} onPick={vi.fn()} />);
    popoverHeight = 80;
    fireEvent.click(stubButton({ top: 740, left: 20 }));
    await screen.findByRole("status");
    expect(popover().style.top).toBe(`${740 - 4 - 80}px`);

    popoverHeight = 200;
    await act(async () => resolve(authors));
    await screen.findByRole("option", { name: "Ada <ada@example.com>" });
    expect(popover().style.top).toBe(`${740 - 4 - 200}px`);
  });

  // Once placed, the popover's max-height caps it (the list shrinks), so the measure must read
  // its natural height: otherwise a list that outgrew the room below never flips above.
  it("flips above when the loaded list outgrows the room below, measuring the uncapped height", async () => {
    let natural = 80;
    Object.defineProperty(Element.prototype, "scrollHeight", {
      configurable: true,
      get(this: HTMLElement) {
        const cap = this.style.maxHeight;
        return cap === "" || cap === "none" ? natural : Math.min(natural, parseFloat(cap));
      },
    });
    let resolve: (value: SignatureInput[]) => void = () => {};
    const load = () =>
      new Promise<SignatureInput[]>((r) => {
        resolve = r;
      });
    render(<CoAuthorPicker load={load} exclude={[]} onPick={vi.fn()} />);
    fireEvent.click(stubButton({ top: 500, left: 20 }));
    await screen.findByRole("status");
    expect(popover()).toHaveAttribute("data-side", "below");

    natural = 300;
    await act(async () => resolve(authors));
    await screen.findByRole("option", { name: "Ada <ada@example.com>" });
    expect(popover()).toHaveAttribute("data-side", "above");
    expect(popover().style.top).toBe(`${500 - 4 - 300}px`);
  });

  it("keeps its side while filtering shrinks the list", async () => {
    render(<CoAuthorPicker load={async () => authors} exclude={[]} onPick={vi.fn()} />);
    // Mid-window: 200 px only fits above (room below is 240 − margins, but not 300).
    popoverHeight = 300;
    fireEvent.click(stubButton({ top: 500, left: 20 }));
    await screen.findByRole("option", { name: "Ada <ada@example.com>" });
    expect(popover()).toHaveAttribute("data-side", "above");

    popoverHeight = 100;
    fireEvent.change(screen.getByRole("combobox", { name: "Filter authors" }), { target: { value: "zzz" } });
    expect(popover()).toHaveAttribute("data-side", "above");
    expect(popover().style.top).toBe(`${500 - 4 - 100}px`);
  });

  it("closes when the button scrolls out of the window", async () => {
    render(<CoAuthorPicker load={async () => authors} exclude={[]} onPick={vi.fn()} />);
    const button = stubButton({ top: 300, left: 20 });
    fireEvent.click(button);
    await screen.findByRole("option", { name: "Ada <ada@example.com>" });

    vi.mocked(button.getBoundingClientRect).mockReturnValue({
      top: 800, bottom: 820, left: 20, right: 140, width: 120, height: 20, x: 20, y: 800, toJSON: () => ({}),
    } as DOMRect);
    act(() => {
      window.dispatchEvent(new Event("scroll"));
    });

    expect(screen.queryByRole("listbox", { name: "Recent authors" })).toBeNull();
    expect(button).toHaveAttribute("aria-expanded", "false");
  });

  it("leaves focus alone when it closes after focus already moved on", async () => {
    render(
      <>
        <CoAuthorPicker load={async () => authors} exclude={[]} onPick={vi.fn()} />
        <textarea aria-label="Commit message" />
      </>,
    );
    const button = stubButton({ top: 300, left: 20 });
    fireEvent.click(button);
    await screen.findByRole("option", { name: "Ada <ada@example.com>" });
    const message = screen.getByRole("textbox", { name: "Commit message" });
    message.focus();

    vi.mocked(button.getBoundingClientRect).mockReturnValue({
      top: 800, bottom: 820, left: 20, right: 140, width: 120, height: 20, x: 20, y: 800, toJSON: () => ({}),
    } as DOMRect);
    act(() => {
      window.dispatchEvent(new Event("scroll"));
    });

    expect(screen.queryByRole("listbox", { name: "Recent authors" })).toBeNull();
    expect(message).toHaveFocus();
  });

  it("closes when the button scrolls out of its scrolling container", async () => {
    const { container } = render(
      <div data-testid="scroller" style={{ overflowY: "auto" }}>
        <CoAuthorPicker load={async () => authors} exclude={[]} onPick={vi.fn()} />
      </div>,
    );
    const scroller = container.querySelector<HTMLElement>('[data-testid="scroller"]')!;
    vi.spyOn(scroller, "getBoundingClientRect").mockReturnValue({
      top: 100, bottom: 400, left: 0, right: 600, width: 600, height: 300, x: 0, y: 100, toJSON: () => ({}),
    } as DOMRect);
    const button = stubButton({ top: 300, left: 20 });
    fireEvent.click(button);
    await screen.findByRole("option", { name: "Ada <ada@example.com>" });

    vi.mocked(button.getBoundingClientRect).mockReturnValue({
      top: 420, bottom: 440, left: 20, right: 140, width: 120, height: 20, x: 20, y: 420, toJSON: () => ({}),
    } as DOMRect);
    act(() => {
      scroller.dispatchEvent(new Event("scroll"));
    });

    expect(screen.queryByRole("listbox", { name: "Recent authors" })).toBeNull();
  });

  it("stops listening for resize and scroll once closed", async () => {
    const remove = vi.spyOn(window, "removeEventListener");
    render(<CoAuthorPicker load={async () => authors} exclude={[]} onPick={vi.fn()} />);
    const button = stubButton({ top: 100, left: 20 });
    fireEvent.click(button);
    await screen.findByRole("option", { name: "Ada <ada@example.com>" });
    fireEvent.click(button);
    expect(remove.mock.calls.map(([type]) => type)).toEqual(expect.arrayContaining(["resize", "scroll"]));
  });
});

// #1283: the backend sends every author of the last 1,000 commits; the picker shows the newest
// 20 until you type, then filters all of them.
describe("CoAuthorPicker with many recent authors", () => {
  const many: SignatureInput[] = Array.from({ length: 30 }, (_, index) => ({
    name: `Author ${index + 1}`,
    email: `author${index + 1}@example.com`,
  }));

  it("lists the newest 20 and says the others are found by typing", async () => {
    render(<CoAuthorPicker load={async () => many} exclude={[]} onPick={vi.fn()} />);
    fireEvent.click(stubButton({ top: 100, left: 20 }));
    await screen.findByRole("option", { name: "Author 1 <author1@example.com>" });
    const options = screen.getAllByRole("option");
    expect(options).toHaveLength(20);
    expect(options[19]).toHaveTextContent("Author 20 <author20@example.com>");
    expect(screen.getByText("The newest 20 of 30 authors. Type to find the others.")).toBeInTheDocument();
  });

  it("filters every author, not only the 20 shown", async () => {
    const onPick = vi.fn();
    render(<CoAuthorPicker load={async () => many} exclude={[]} onPick={onPick} />);
    fireEvent.click(stubButton({ top: 100, left: 20 }));
    await screen.findByRole("option", { name: "Author 1 <author1@example.com>" });
    fireEvent.change(screen.getByRole("combobox", { name: "Filter authors" }), { target: { value: "author 27" } });
    expect(screen.getAllByRole("option").map((option) => option.textContent)).toEqual(["Author 27 <author27@example.com>"]);
    expect(screen.queryByText(/Type to find the others/)).toBeNull();
    fireEvent.keyDown(screen.getByRole("combobox", { name: "Filter authors" }), { key: "Enter" });
    expect(onPick).toHaveBeenCalledWith({ name: "Author 27", email: "author27@example.com" });
  });
});
