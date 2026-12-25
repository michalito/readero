// The bridge between the native application and the reading surface. It lives in
// a named script world that publication content cannot reach.
import { Publication } from "./publication.js";
import { Surface } from "./surface.js";

export async function start(config, nativeSend) {
  // Text that was cut inside a character is no text to the application, which
  // would refuse the whole message.
  const wellFormed = (_, value) =>
    typeof value === "string" ? value.toWellFormed() : value;
  const send = (message) => nativeSend(JSON.stringify(message, wellFormed));
  const base = `readero://${config.host}/`;
  const markdown = config.format === "markdown";
  const publication = await Publication.open(
    async (name) => {
      const path = name.split("/").map(encodeURIComponent).join("/");
      const response = await fetch(base + path);
      return response.ok ? response : null;
    },
    markdown ? base : null,
  );
  const surface = new Surface(publication, {
    root: document.getElementById("reader"),
    revision: config.revision,
    settings: config.settings,
    siblings: markdown,
    send,
  });
  globalThis.readeroCommand = (message) => surface.command(message);
  globalThis.readeroCaptureSelection = (serial) => surface.capture(serial);
  globalThis.readeroResolvePassage = (passage) =>
    surface.resolvePassage(passage);
  globalThis.readeroCheckpoint = () => surface.checkpoint();
  globalThis.readeroDiagnostics = () => surface.diagnostics();
  const locator = await surface.open(config.locator, config.changed);
  send({
    type: "ready",
    title: (publication.title ?? config.title).slice(0, 600),
    toc: publication.contents,
    locator,
    total: publication.sections.length,
  });
}
