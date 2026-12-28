import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { apiClient } from "../api/client";
import type { WebChatAttachment } from "../api/generated/web";
import { AttachmentList, ChatPage } from "./ChatPage";

function attachment(overrides: Partial<WebChatAttachment> = {}): WebChatAttachment {
  return {
    fileName: "report.pdf",
    sizeBytes: 2048,
    mimeType: "application/pdf",
    accepted: true,
    policyReason: "stored and forwarded to live session",
    dataBase64: null,
    storedPath: "~/.archon/web/uploads/webmsg_test/report.pdf",
    documentId: null,
    failure: null,
    ...overrides,
  };
}

describe("chat attachment chips", () => {
  it("shows the docs id the ingest assigned", () => {
    render(<AttachmentList attachments={[attachment({ documentId: "doc_9f2c" })]} />);

    expect(screen.getByText("report.pdf")).toBeTruthy();
    expect(screen.getByText(/ingested as doc_9f2c/)).toBeTruthy();
  });

  it("shows no id for an attachment that was stored but never ingested", () => {
    render(<AttachmentList attachments={[attachment()]} />);

    expect(screen.getByText("stored")).toBeTruthy();
    expect(screen.queryByText(/ingested as/)).toBeNull();
  });

  it("does not render an empty id as if it were a real one", () => {
    // An empty string is absence, not a document. It must not reach the chip.
    render(<AttachmentList attachments={[attachment({ documentId: "" })]} />);

    expect(screen.queryByText(/ingested as/)).toBeNull();
  });

  it("shows the failure beside the id of a document whose stage failed", () => {
    const failure = "pipeline stage failed: paragraphs [doc_9f2c]: bad block";
    render(<AttachmentList attachments={[attachment({ documentId: "doc_9f2c", failure })]} />);

    expect(screen.getByText(/ingested as doc_9f2c/)).toBeTruthy();
    expect(screen.getByText(failure)).toBeTruthy();
  });
});

describe("a turn the server stopped", () => {
  beforeEach(() => {
    Element.prototype.scrollIntoView = vi.fn();
    vi.spyOn(apiClient, "chatHistory").mockResolvedValue({ messages: [], storedPath: "", truncated: false });
  });

  it("shows why, and what became of each attachment", async () => {
    vi.spyOn(apiClient, "submitChat").mockResolvedValue({
      messageId: "webmsg_test",
      accepted: false,
      createdAtMs: 1770000000,
      policyReason: "message not sent: report.pdf: a required dependency is missing",
      storedPath: "",
      reply: "",
      attachments: [attachment({ failure: "not attempted: the turn stopped on a.pdf" })],
    });
    const { container } = render(<ChatPage />);
    fireEvent.change(screen.getByLabelText("Message"), { target: { value: "summarise" } });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));

    expect(await screen.findByText(/message not sent: report\.pdf/)).toBeTruthy();
    expect(screen.getByText("not attempted: the turn stopped on a.pdf")).toBeTruthy();
    expect(container.querySelector(".message--pending")).toBeNull();
  });
});
