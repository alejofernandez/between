// US-073: the panels in which a person writes comments and sends them once. They
// belong to the trusted host: the viewer only names lines, and never gets a text.
import { byteLength, displayBytes, displayLine, limits, type ChooseMessage, type FileChange, type Place, type Row, type Session } from "./contract";
import { commentStore, type Draft, type Kept } from "./comments";

/** What is known about the request that sent the feedback. After `unknown` it can
 * have arrived. */
export type Sent = "received" | "denied" | "refused" | "busy" | "unknown";

type Host = {
  session: Session;
  /** Whether the session can continue after a reload. */
  continues: boolean;
  post: (body: unknown) => Promise<Sent>;
  /** Tell the viewer which lines have a comment. */
  mark: (places: Place[]) => void;
  focusViewer: () => void;
  /** End the page with a message in the status. */
  end: (message: string) => void;
};

const warnSeconds = 600;
const count = (value: number) => value.toLocaleString("en-US");
const element = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
const linesOf = ({ side, first, last }: Place) => `${side} ${first === last ? `line ${first}` : `lines ${first}-${last}`}`;
// The server refuses half of a surrogate pair, which is no character.
const wellFormed = (text: string) => text.replace(/\p{Surrogate}/gu, "\ufffd");
const isEmpty = (text: string) => text.trim() === "";

export function createReview({ session, continues, post, mark, focusViewer, end }: Host) {
  const store = commentStore(continues);
  // The text of the lines that passed through the host, by file, side and number.
  const code = new Map<string, Record<Place["side"], Map<number, string>>>();
  const files = new Map<string, FileChange>();
  const bar = element("review-bar"), note = element("review-note"), open = element("review-open"), time = element("review-time");
  const commentPanel = element("comment-panel"), place = element("comment-place"), lines = element("comment-code");
  const less = element("comment-less"), more = element("comment-more"), text = element<HTMLTextAreaElement>("comment-text");
  const room = element("comment-room"), commentNote = element("comment-note"), save = element("comment-save");
  const sendPanel = element("send-panel"), list = element("send-list"), general = element<HTMLTextAreaElement>("general-text");
  const generalRoom = element("general-room"), sendNote = element("send-note"), send = element("send-button"), back = element("send-back");
  let shown: "nothing" | "comment" | "send" | "ended" = "nothing";
  // The panel that comes back after a comment.
  let from: "nothing" | "send" = "nothing";
  let before = "";
  // The first Escape with a text that is not saved only says so.
  let warned = false;
  let sending = false;
  let sent: Sent | undefined;

  const kept = () => store.read();
  function write(change: Partial<Kept>) {
    store.write({ ...kept(), ...change });
    // No listener without a text, because it can keep a browser from storing the page.
    const { comments, general, draft } = kept();
    const unsent = comments.length > 0 || !isEmpty(general) || (draft !== undefined && !isEmpty(draft.text));
    if (store.lostOnReload && unsent && shown !== "ended") window.addEventListener("beforeunload", stay);
    else window.removeEventListener("beforeunload", stay);
  }
  // The browser asks in its own words.
  function stay(event: BeforeUnloadEvent) {
    event.preventDefault();
    event.returnValue = "";
  }

  const nameOf = ({ fileId, side }: Place) => {
    const file = files.get(fileId)!;
    return displayBytes((side === "old" ? file.oldPath : file.newPath)!);
  };
  const describe = (value: Place) => `${nameOf(value)}, ${linesOf(value)}`;

  function bodyOf({ comments, general }: Kept) {
    return {
      v: 11, resource: session.comparison, generation: session.generation,
      comments: comments.map(({ fileId, side, first, last, text }) => ({ fileId, side, first, last, text: wellFormed(text) })),
      general: isEmpty(general) ? null : wellFormed(general),
    };
  }
  // The bytes left for this text, by itself and in the whole request.
  function roomFor(text: string, all: Kept) {
    return Math.min(limits.commentBytes - byteLength(text), limits.reviewBytes - byteLength(JSON.stringify(bodyOf(all))));
  }
  const roomText = (left: number) => `${count(Math.abs(left))} ${Math.abs(left) === 1 ? "byte" : "bytes"} ${left < 0 ? "too long" : "left"}`;
  const setDisabled = (button: Element, disabled: boolean) => button.setAttribute("aria-disabled", String(disabled));
  const isDisabled = (button: Element) => button.getAttribute("aria-disabled") === "true";

  function show(next: typeof shown) {
    shown = next;
    bar.hidden = next !== "nothing";
    commentPanel.hidden = next !== "comment";
    sendPanel.hidden = next !== "send";
  }

  function showCount(extra = "") {
    const { length } = kept().comments;
    note.textContent = extra || (length === 0 ? "Press a line number to comment on it." : `${length} ${length === 1 ? "comment" : "comments"}, not sent`);
  }

  // With the draft in the place of the comment that it changes.
  function withDraft({ comments, general, draft }: Kept): Kept {
    if (!draft) return { comments, general };
    const { index, ...comment } = draft;
    return { general, comments: index === undefined ? [...comments, comment] : comments.map((value, at) => at === index ? comment : value) };
  }

  function showDraft() {
    const draft = kept().draft!;
    const known = code.get(draft.fileId)![draft.side];
    place.textContent = describe(draft);
    const width = String(draft.last).length;
    const numbers = Array.from({ length: draft.last - draft.first + 1 }, (_, at) => draft.first + at);
    lines.textContent = numbers.map(number => `${String(number).padStart(width)}  ${known.get(number) ?? ""}`).join("\n");
    setDisabled(less, draft.first === draft.last);
    setDisabled(more, !known.has(draft.last + 1) || numbers.length >= limits.commentLines);
    const left = roomFor(draft.text, withDraft(kept()));
    room.textContent = roomText(left);
    setDisabled(save, left < 0 || isEmpty(draft.text));
  }

  function openComment(draft: Draft, returnTo: typeof from) {
    from = returnTo;
    before = JSON.stringify(draft);
    warned = false;
    commentNote.textContent = "";
    text.value = draft.text;
    element("comment-remove").hidden = draft.index === undefined;
    write({ draft });
    show("comment");
    showDraft();
    lines.scrollTop = 0;
    text.focus();
  }

  function changeDraft(change: Partial<Draft>) {
    warned = false;
    commentNote.textContent = "";
    write({ draft: { ...kept().draft!, ...change } });
    showDraft();
  }

  // `comments` is what is kept from now on, without the draft.
  function closeComment(comments = kept().comments) {
    const changed = comments !== kept().comments;
    write({ comments, draft: undefined });
    text.value = "";
    if (changed) mark(comments.map(({ fileId, side, first, last }) => ({ fileId, side, first, last })));
    if (from === "send") openSend();
    else {
      show("nothing");
      showCount();
      // Firefox does not move the focus into a frame while it handles a key.
      setTimeout(() => { if (shown === "nothing") focusViewer(); });
    }
  }

  function leaveComment() {
    const draft = kept().draft!;
    if (!warned && JSON.stringify(draft) !== before && !isEmpty(draft.text)) {
      warned = true;
      commentNote.textContent = "This comment is not saved. Press Escape or Cancel again to discard the change.";
      return;
    }
    closeComment();
  }

  function saveComment() {
    if (isDisabled(save)) return;
    closeComment(withDraft(kept()).comments);
  }

  const without = (index: number) => kept().comments.filter((_, at) => at !== index);

  function showGeneral() {
    const left = roomFor(general.value, kept());
    generalRoom.textContent = roomText(left);
    setDisabled(send, left < 0 || sending);
  }

  function button(label: string, name: string, press: () => void) {
    const made = document.createElement("button");
    made.type = "button";
    made.className = "read-button";
    made.textContent = label;
    made.setAttribute("aria-label", name);
    made.onclick = () => { if (!sending) press(); };
    return made;
  }

  function showList() {
    const { comments } = kept();
    list.replaceChildren(...comments.map((comment, index) => {
      const item = document.createElement("li");
      const where = document.createElement("p");
      where.className = "comment-place";
      where.textContent = describe(comment);
      const said = document.createElement("p");
      said.className = "comment-said";
      said.textContent = comment.text;
      const buttons = document.createElement("div");
      buttons.className = "review-buttons";
      buttons.append(
        button("Edit", `Edit the comment on ${describe(comment)}`, () => openComment({ ...comment, index }, "send")),
        button("Remove", `Remove the comment on ${describe(comment)}`, () => {
          write({ comments: without(index) });
          mark(kept().comments.map(({ fileId, side, first, last }) => ({ fileId, side, first, last })));
          showList();
          showGeneral();
          sendNote.textContent = "Comment removed.";
          element("send-title").focus();
        }));
      item.append(where, said, buttons);
      return item;
    }));
    element("send-none").hidden = comments.length > 0;
  }

  function openSend() {
    show("send");
    general.value = kept().general;
    sendNote.textContent = "";
    showList();
    showGeneral();
    sendPanel.scrollTop = 0;
    element("send-title").focus();
  }

  function closeSend() {
    if (sending) return;
    show("nothing");
    showCount();
    open.focus();
  }

  const failures = {
    refused: "Between refused the feedback, so nothing was sent. Change it and press Send again, or copy your text.",
    busy: "Between is still busy with an earlier request, so nothing was sent. Press Send again.",
    unknown: "There was no answer, so it is not known whether the feedback arrived. Look at the terminal. You can also press Send again: Between takes feedback only once.",
  } as const;

  async function sendAll() {
    if (sending || isDisabled(send)) return;
    sending = true;
    general.readOnly = true;
    setDisabled(send, true);
    setDisabled(back, true);
    sendNote.textContent = "Sending…";
    const result = await post(bodyOf(kept()));
    sending = false;
    general.readOnly = false;
    setDisabled(back, false);
    // The page can have ended in the meantime.
    if (shown !== "send") return;
    // An earlier request without an answer can have arrived.
    if (result === "received") sent = result;
    else if (result === "unknown") sent = "unknown";
    if (result === "received") end("Feedback sent. This session has ended.");
    else if (result === "denied") end("This session has ended.");
    else {
      sendNote.textContent = failures[result];
      showGeneral();
    }
  }

  // What was written, as text to copy.
  function written({ comments, general }: Kept) {
    return [...comments.map(comment => `${describe(comment)}\n${comment.text}`), ...isEmpty(general) ? [] : [`General\n${general}`]].join("\n\n");
  }

  const endings = {
    received: ["Feedback sent", "Between received your feedback, and the session has ended. You can close this page."],
    unknown: ["It is not known whether the feedback arrived", "The session has ended. Look at the terminal, or ask the person who started Between."],
    none: ["The feedback was not sent", "The session has ended, so it cannot be sent any more. You can copy your text."],
  } as const;

  /** The session is over. Nothing can be sent, and the text stays to be copied. */
  function ended() {
    if (shown === "ended") return;
    clearTimeout(warning);
    clearTimeout(last);
    show("ended");
    bar.hidden = time.hidden = true;
    // A comment that is being written is not lost either.
    const { draft, ...saved } = kept();
    const text = written(draft && !isEmpty(draft.text) && sent !== "received" ? withDraft(kept()) : saved);
    store.delete();
    window.removeEventListener("beforeunload", stay);
    code.clear();
    if (!sent && text === "") return;
    // While a request is under way, nobody knows.
    const [title, words] = endings[sent === "received" ? "received" : sent === "unknown" || sending ? "unknown" : "none"];
    element("ended-title").textContent = title;
    element("ended-words").textContent = words;
    const copy = element<HTMLTextAreaElement>("ended-text");
    copy.value = text;
    copy.onfocus = () => copy.select();
    element("ended-copy").hidden = text === "";
    element("ended-panel").hidden = false;
    element("ended-title").focus();
  }

  const press = (id: string, action: () => void) => { element(id).onclick = event => { if (!isDisabled(event.currentTarget as Element)) action(); }; };
  press("comment-less", () => changeDraft({ last: kept().draft!.last - 1 }));
  press("comment-more", () => {
    changeDraft({ last: kept().draft!.last + 1 });
    lines.scrollTop = lines.scrollHeight;
  });
  press("comment-save", saveComment);
  press("comment-cancel", leaveComment);
  press("comment-remove", () => closeComment(without(kept().draft!.index!)));
  press("review-open", openSend);
  press("send-back", closeSend);
  press("send-button", () => void sendAll());
  text.oninput = () => changeDraft({ text: text.value });
  general.oninput = () => { write({ general: general.value }); showGeneral(); };
  const escape = (leave: () => void) => (event: KeyboardEvent) => {
    // The Escape that ends the input of a character is not for the panel.
    if (event.key !== "Escape" || event.isComposing || event.repeat) return;
    event.preventDefault();
    leave();
  };
  commentPanel.onkeydown = escape(leaveComment);
  sendPanel.onkeydown = escape(closeSend);

  // The page ends by itself, because nothing else tells it while a person writes.
  const { remaining } = session.review!;
  const at = new Date(Date.now() + remaining * 1000);
  const warning = setTimeout(() => {
    time.textContent = `This session ends at ${at.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}. Comments cannot be sent after that.`;
    time.hidden = false;
  }, Math.max(0, remaining - warnSeconds) * 1000);
  const last = setTimeout(() => end("This session has ended."), remaining * 1000);
  show("nothing");
  showCount();

  return {
    ended,
    /** The files of the comparison, which stays the same during a review. */
    list(all: readonly FileChange[]) { for (const file of all) files.set(file.id, file); },
    /** Lines that go to the viewer. The host shows a person their text again. */
    learn(fileId: string, rows: readonly Row[]) {
      if (shown === "ended") return;
      let known = code.get(fileId);
      if (!known) code.set(fileId, known = { old: new Map(), new: new Map() });
      for (const { old, new: next, text, cut } of rows) {
        const line = (cut && cut.before > 0 ? "…" : "") + displayLine(text) + (cut && cut.after > 0 ? "…" : "");
        if (old !== null) known.old.set(old, line);
        if (next !== null) known.new.set(next, line);
      }
    },
    /** What the viewer says that a person chose. Returns false if the viewer was
     * never given one of these lines, which no person can have chosen. */
    choose({ fileId, side, first, last }: ChooseMessage): boolean {
      const known = code.get(fileId)?.[side];
      if (!known) return false;
      for (let number = first; number <= last; number++) if (!known.has(number)) return false;
      // A panel is open, and only the person closes it.
      if (shown !== "nothing") return true;
      const { comments } = kept();
      const index = first !== last ? -1 : comments.findIndex(comment => comment.fileId === fileId && comment.side === side && comment.first <= first && first <= comment.last);
      if (index >= 0) openComment({ ...comments[index], index }, "nothing");
      else if (comments.length >= limits.comments) showCount(`${limits.comments} comments are the most in one review.`);
      else openComment({ fileId, side, first, last, text: "" }, "nothing");
      return true;
    },
  };
}
