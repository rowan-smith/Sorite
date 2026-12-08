// Accessibility audit of the rendered workbench (task 012). Loaded only by
// the self-test and the browser harness. It checks what assistive
// technology needs from the DOM, in the engine actually running: every
// control has an accessible name, dialogs are named and modal, tabs say
// which one is selected, ids are unique, no positive tabindex, decorative
// SVG is hidden, and editors are multi-line textboxes. Returns problems.

const CONTROLS =
  'button, a[href], input:not([type="hidden"]), select, textarea, [role="button"], [role="tab"], [role="menuitem"], [role="option"], [role="checkbox"], [role="radio"], [role="switch"], [role="textbox"], [contenteditable="true"]';

function visible(el: Element): boolean {
  if (el.closest("[hidden], [aria-hidden='true']")) return false;
  const style = getComputedStyle(el);
  return style.display !== "none" && style.visibility !== "hidden";
}

function textOf(el: Element): string {
  return (el.textContent ?? "").replace(/\s+/g, " ").trim();
}

/** The accessible name, by the main steps of the accname algorithm. */
export function accessibleName(el: Element): string {
  const doc = el.ownerDocument;
  const labelledby = el.getAttribute("aria-labelledby");
  if (labelledby) {
    const text = labelledby
      .split(/\s+/)
      .map((id) => doc.getElementById(id))
      .filter((e): e is HTMLElement => !!e)
      .map(textOf)
      .join(" ")
      .trim();
    if (text) return text;
  }
  const label = el.getAttribute("aria-label")?.trim();
  if (label) return label;
  if (el instanceof HTMLInputElement || el instanceof HTMLSelectElement || el instanceof HTMLTextAreaElement) {
    const labels = Array.from(el.labels ?? [])
      .map(textOf)
      .join(" ")
      .trim();
    if (labels) return labels;
    if (el instanceof HTMLInputElement && (el.type === "button" || el.type === "submit") && el.value) return el.value;
  } else {
    const text = textOf(el);
    if (text) return text;
  }
  return el.getAttribute("title")?.trim() ?? "";
}

/** Containers (dialogs, landmarks) are named only by aria attributes. */
function ownName(el: Element): boolean {
  return !!(el.getAttribute("aria-label")?.trim() || el.getAttribute("aria-labelledby"));
}

function describe(el: Element): string {
  const id = el.id ? `#${el.id}` : "";
  const cls = typeof el.className === "string" && el.className ? `.${el.className.split(/\s+/)[0]}` : "";
  const html = el.outerHTML.slice(0, 80);
  return `${el.tagName.toLowerCase()}${id}${cls} ${html}`;
}

export function auditAccessibility(root: ParentNode = document): string[] {
  const problems: string[] = [];
  for (const el of Array.from(root.querySelectorAll(CONTROLS))) {
    if (!visible(el)) continue;
    // CodeMirror's content element is named through the editor below.
    if (el.classList.contains("cm-content")) continue;
    if (!accessibleName(el)) problems.push(`no accessible name: ${describe(el)}`);
  }
  for (const el of Array.from(root.querySelectorAll('[role="dialog"], dialog'))) {
    if (!visible(el)) continue;
    if (!ownName(el)) problems.push(`unnamed dialog: ${describe(el)}`);
    if (el.getAttribute("role") === "dialog" && el.getAttribute("aria-modal") !== "true") problems.push(`dialog not modal: ${describe(el)}`);
  }
  for (const el of Array.from(root.querySelectorAll('[role="tab"]'))) {
    if (!el.hasAttribute("aria-selected")) problems.push(`tab without aria-selected: ${describe(el)}`);
  }
  for (const el of Array.from(root.querySelectorAll("[tabindex]"))) {
    if (Number(el.getAttribute("tabindex")) > 0) problems.push(`positive tabindex: ${describe(el)}`);
  }
  const seen = new Set<string>();
  for (const el of Array.from(root.querySelectorAll("[id]"))) {
    if (seen.has(el.id)) problems.push(`duplicate id: ${el.id}`);
    seen.add(el.id);
  }
  for (const svg of Array.from(root.querySelectorAll("svg"))) {
    if (!visible(svg)) continue;
    const named = svg.getAttribute("aria-label") || svg.querySelector("title");
    const insideNamed = svg.parentElement && accessibleName(svg.parentElement);
    if (!named && svg.getAttribute("aria-hidden") !== "true" && !insideNamed) problems.push(`unlabelled svg: ${describe(svg)}`);
  }
  for (const content of Array.from(root.querySelectorAll(".cm-content"))) {
    if (!visible(content)) continue;
    if (content.getAttribute("role") !== "textbox") problems.push("editor content is not a textbox");
    if (content.getAttribute("aria-multiline") !== "true") problems.push("editor content is not multi-line");
  }
  const landmarks = ["nav", "main", "aside", "footer", "header"];
  for (const tag of landmarks) {
    const all = Array.from(root.querySelectorAll(tag)).filter(visible);
    if (all.length > 1 && all.some((e) => !ownName(e))) {
      problems.push(`several <${tag}> landmarks without names`);
    }
  }
  return problems;
}
