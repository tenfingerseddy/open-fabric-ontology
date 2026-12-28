# Open Fabric Ontology app

One React page, built into a single file: `bundle/index.html`. The server embeds it (`--ui`) and the Fabric App host pack serves the same file.

```bash
npm install
npm run build   # type check, then bundle/index.html
npm test        # clicks through every screen at 1200x720, 1280x800 and 1440x900
```

- Served over HTTP, the page reads `GET /v1/app/snapshot` once and runs no live query until someone clicks.
- Opened as a file, or with `?demo=1`, it shows the Contoso sample workspace and calls nothing.
- The helpers (related meanings, "Describe a change", suggested briefs, personal details) ask `/v1/app/ai/*` only while Fabric Local AI is on or not set up. Switched off, or in the sample, fixed rules in the page answer. A brief is labelled Suggested only when the server says it was suggested and checked.
- `npm test` uses the headless browser from `npx playwright install chromium`, or the one in `CHROME_PATH`.
- A page that embeds the app can set `window.openFabricOntologyHost = { baseUrl, getToken }` first to use another address or a sign-in token.

| File | Job |
|---|---|
| `src/host.ts` | Every call to the server |
| `src/liveData.ts` | Turns a published ontology into what the screens draw, and drafts into patches |
| `src/engine.ts` | Names, drafts, Ripple, what is waiting |
| `src/local.ts` | Fixed rules that run in the page: related meanings, reading a described change, personal details |
| `src/demoData.ts` | The sample workspace |
| `src/components/` | Top bar, navigation tree, Map, details, To decide, Publish |
| `qa/` | Browser checks |
