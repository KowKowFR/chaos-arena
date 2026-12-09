# Chaos Arena — UI/UX specification

This folder is the reference for the web UI (milestone M5). Build the screens to match it.

| Path | Content |
| --- | --- |
| `DESIGN.md` | This specification: principles, tokens, components, motion, every screen |
| `tokens.css` | Colors (light and dark), radii, easing, fonts, motion classes. Import as-is |
| `logo/` | Logo mark and lockups (light, dark, mono, animated) as SVG |
| `reference/*.dc.html` | Mockup sources of each screen. Read them for exact layout, copy, spacing and the animation logic. They use a mockup runtime (`<x-dc>`, `{{holes}}`, `<sc-for>`, `<sc-if>`, a `renderVals()` class), so port them to React components; do not ship them. Data inside them is sample data. |

## 1. Principles

- **Language.** The product UI is in French, like the reference mockups. Every string lives in the i18n layer (`web/src/i18n/`): `en.ts` is the reference shape (English), `fr.ts` the French dictionary the UI ships with, typed against it so a key missing in French fails the type check. Code, comments and docs stay in English; the UI copy quoted in this file is the French copy, with its English meaning in brackets where it helps. Dates, times and numbers are written for `fr-FR` (`12 345`, `62 %`, `7 déc.`), money stays in US dollars (`0,61 $`), and the page is `<html lang="fr">`. Product names stay as they are (Chaos Arena, Red, Blue, model names, fault kinds as identifiers); the fault kinds get a French label.

- **Clean and modern.** Neutral surfaces, generous spacing, one accent per meaning. Red and blue are reserved for the two sides; green means healthy; amber means threshold or sample data.
- **Light and dark are equal citizens.** Every screen works in both. The user toggles with a button; the choice is saved in `localStorage` and defaults to the system preference.
- **Live by default.** The product is a match: numbers move, text types itself, lines extend. Motion explains what is happening, never decorates.
- **Smooth motion.** Ease-out `cubic-bezier(.22,1,.36,1)` for entrances and value changes, ease-in-out `cubic-bezier(.65,0,.35,1)` for loops. Respect `prefers-reduced-motion`.
- **Honest data.** Sample or estimated numbers carry an amber "Données d'exemple" (sample data) or "Estimation" (estimate) badge.
- **Accessible (WCAG 2.1 AA).** Real `<button>`, `<a>`, `<label>`; `aria-label` on icon buttons; `aria-pressed` / `aria-selected` on toggles and tabs; text contrast 4.5:1 minimum; color never the only signal (dots come with labels). One `h1` per screen, an `h2` per card, an `h3` per section inside a card; every card that is a region of the page is a `<section>` named by its title, and nothing smaller is a landmark. Every element that scrolls is a focus stop. The focus ring is the neutral 2 px `--tx` outline of `base.css`, never removed from something focusable. Live regions say one short sentence per change (never an output, never a stream of text) and say nothing of what was there when the screen opened. `web/src/accessibility.test.tsx` runs axe-core (through jest-axe) on every screen in its main states; contrast, which jsdom cannot measure, is checked on the tokens by `web/src/styles/contrast.test.ts`.

## 2. Brand

**Logo meaning**: two chevrons facing each other (red = attack, blue = defence) around a dot (the service), inside a dashed ring (the arena).

- Mark: `logo/mark-light.svg`, `logo/mark-dark.svg`, `logo/mark-mono.svg` (uses `currentColor`).
- Lockup with wordmark "Chaos Arena" in Geist 600, letter-spacing −0.045em: `logo/lockup-light.svg`, `logo/lockup-dark.svg`.
- Animated mark: `logo/mark-animated.svg`. Chevrons move 5 px toward the center and back (2.4 s, ease-in-out), the dot emits a fading halo (2.4 s), the ring rotates (22 s, linear). Used on the home hero and the brand page.
- Favicon: the mark, served from `web/public/`. `favicon.svg` follows the browser's theme with the colours of `logo/mark-light.svg` and `logo/mark-dark.svg`. `favicon.ico` (32 px) is rendered from `logo/mark-light.svg` for browsers without SVG favicons. `apple-touch-icon.png` (180 px) is the same mark at 74 % on the light `--bg`, for home screens.
- In the UI chrome (sidebar, header) the mark is 26–30 px, static, colors from tokens (`--re`, `--bl`, `--tx`, ring `--mu` at 55 % opacity).

## 3. Tokens

See `tokens.css`. Summary:

| Token | Light | Dark | Use |
| --- | --- | --- | --- |
| `--bg` | `#F7F7F8` | `#0B0C0F` | Page |
| `--sf` | `#FFFFFF` | `#131418` | Cards |
| `--sf2` | `#F1F2F4` | `#1A1C21` | Insets, tracks, terminals |
| `--bd` | `#E6E7EA` | `#25272E` | Borders, grid lines |
| `--tx` | `#0B0C0F` | `#EDEEF0` | Text, primary button |
| `--mu` | `#5B616E` | `#9BA1AD` | Secondary text |
| `--re` | `#BA162A` | `#FF6369` | Red side, errors |
| `--bl` | `#3456CF` | `#7C9CFF` | Blue side, main series |
| `--gr` | `#036F44` | `#4CC38A` | Healthy, allowed |
| `--am` | `#925001` | `#F0A04B` | Thresholds, sample data |

**Light accents, changed on 2026-12-08.** The light values of `--re`, `--bl`, `--gr` and `--am` were `#E5484D`, `#3E63DD`, `#2F9E68` and `#C9761F`. As text they missed the 4.5:1 of §1: red, green and amber measured 3.0–3.9:1 on the surfaces, and all four 2.6–4.3:1 on their 14 % tints (badges, terminal tags). Each keeps its hue (OKLCH 23°, 267°, 158°, 60°) and is darker (OKLCH lightness 63, 54, 62, 64 → 51, 50, 48, 50), just enough to pass 4.5:1 as text on `--bg`, `--sf` and `--sf2` and on its own tints over them, with a small margin for 8-bit rounding. `--reS` and `--blS` follow the new values at the same alpha. The dark theme is unchanged. `web/src/styles/contrast.test.ts` checks every pairing in both themes: text 4.5:1, large text and graphics (lines, dots, chips) 3:1. The logo files in `logo/` keep the original red and blue; the mark drawn in the app follows the tokens.

**Typography**: Geist for UI, Geist Mono for numbers in tables, logs, commands, clocks and model ids. Use `font-variant-numeric: tabular-nums` for counters.

| Role | Size / weight / tracking |
| --- | --- |
| Hero title | clamp(44px, 6.6vw, 84px) / 600 / −0.05em |
| Page title | 34–36px / 600 / −0.035em |
| Section title (marketing) | 42px / 600 / −0.035em |
| Card title | 15–16px / 500–600 |
| Big number | 30–44px / 600 / −0.04em |
| Body | 15–17px / 400, line-height 1.6 |
| Caption, labels | 12–13.5px / 400–500, color `--mu` |

**Spacing**: 4 px base. Cards: padding 18–24 px, gap 12–16 px between cards. Page padding 24 px on mobile; from 768 px, every app screen (sidebar layout) uses the same `40px 48px 64px`, so that titles line up from one screen to the next (decided 2026-12-09, #200). Content max width 1040–1180 px.

**Radius**: 8 (buttons), 10–12 (inputs, rows, insets), 18 (cards), 22 (hero preview), 999 (pills).

## 4. Components

| Component | Spec |
| --- | --- |
| Primary button | Background `--tx`, text `--bg`, 500, padding 12–14 × 20–22, radius 12. Hover: translateY(−1/−2 px), opacity .9 |
| Secondary button | Background `--sf`, 1 px `--bd` border, same metrics |
| Icon button | 38–40 px square, radius 10, `aria-label` required |
| Card | `--sf`, 1 px `--bd`, radius 18. Optional hover lift (−4/−5 px + `--sh`) on marketing cards only |
| Segmented control | Track `--sf2` padding 4 radius 10–12; active segment `--sf` + small shadow; used for rounds, periods, AI/Baseline, result tabs |
| Selectable option row | Radio dot (18 px, 5 px colored border when selected), title + description, selected state: colored border + tinted background + 3 px tinted ring |
| Toggle switch | 30 × 18 track, 14 px knob, `--gr` when on, knob slides 12 px with ease-out .35 s |
| Badge / pill | 12–13 px, 500, padding 3–5 × 9–11, radius 999, tinted background with matching text (`--reS`/`--re`, `--blS`/`--bl`, 14 % mix for green and amber) |
| Live dot | 6–7 px circle with `.ca-live` pulse |
| Side chip | 8 × 8 px square radius 3 in `--re` or `--bl` next to "Red" / "Blue" |
| Terminal | `--sf2` or `--bg` inset, radius 12, Geist Mono 12.5 px, line-height 1.65–1.75; caret = 7 × 14 px block with `.ca-caret` |
| Progress bar | 6–8 px track `--sf2`, fill animates `width` .4–.9 s ease-out |
| Sidebar (app screens) | 220–248 px, logo, nav items with 16 px stroke icons (active: `--sf2` background, 500), footer with cluster status card and theme toggle. Wraps above content on narrow screens |

Icons: 1.8 px stroke, round caps, 16–20 px, `currentColor`. No emoji.

## 5. Motion catalogue

| Motion | Where | Spec |
| --- | --- | --- |
| Entrance | Every screen | `ca-up` (16 px rise + fade, .8 s ease-out), staggered by .1 s per block |
| Scroll reveal | Home sections | `ca-reveal` (CSS scroll-driven; falls back to visible) |
| Theme switch | Everywhere | Color transitions .45 s |
| Typing | Hero verb, home preview terminal | Reveal characters progressively (≈ 2–5 chars per 100–200 ms) with a blinking caret. The agents' reasoning on Live is no longer typed (#200): each step of the activity timeline appears whole with `ca-up`, and the latest thought ends with the caret |
| Count-up | Home stats, usage KPIs | Values ease from 0 with cubic ease-out over ≈ 1 s; restart when the period changes |
| Line drawing | Latency and token charts | Path extends as data arrives; head dot moves with `transform` transition matching the tick |
| Flow dots | Live traffic map | Dots travel along each edge (`ca-flow`, 1.1 s). Degraded edge: red dashed stroke, dots red and slowed to 3.4 s |
| Phase progress | Live header, home round steps | Segment fill animates width .5–.6 s ease-out; active step lifts 6 px with shadow |
| Bars | Results, usage | Widths animate .9 s ease-out on load and on tab change |
| Donut / gauge | Usage | `stroke-dasharray` grows with the count-up |
| Blur reveal | Red's secret answer sheet, Red's attack step | `filter: blur(7px) → none` and opacity .6 → 1 over .6 s |
| Marquee | Home "Built with" | Infinite horizontal scroll, 28 s, edge fade mask |
| Live dot | Anything live | Pulse 1.8 s |
| Arena | Live (§6.4.1) | 3D scene at 30 fps at most, only while something moves: typing hands (≈ 6.5 strokes a second), breathing, blinking servers, the dashed ring turning once in 22 s; the rack's color eased over 450 ms (time constant); attack flash 0.9 s and floor wave 1.1 s; a winner bounces 2.6 s. Under reduced motion nothing moves by itself and each change is drawn once |

Update rates: live UI state at 5–10 Hz maximum; batch incoming text deltas every 100 ms.

## 6. Screens

All app screens share the sidebar layout. Marketing home uses a top navigation. Reference sources are in `reference/`.

### 6.1 Brand page — `00-brand.dc.html`
Light and dark lockups side by side with the animated mark and sample buttons and badges; color pairs (light/dark) for Red, Blue, Green, Amber, Background, Surface; typography samples. Internal page, optional in the product.

### 6.2 Home — `01-home.dc.html`
Top nav: logo, En direct (Live, with live dot), Tournois, Consommation, Charte, theme toggle, primary "Lancer un match".
1. Hero: animated mark (96 px); live pill linking to Live ("En direct · Manche 07 · Blue 538 – Red 412", scores update); title "Un modèle casse tout. / Un autre [répare. | diagnostique. | enquête. | tient bon.]" with the verb typed and rotating every 3 s; subtitle; two CTAs.
2. Live preview card (window chrome with three dots, round label, clock): left column with Red and Blue scores and model names plus Blue's terminal typing commands; right column with a p95 latency chart drawing in a loop with a moving head dot, threshold line in amber.
3. Stats row (count-up): 8 fault types, 20 rounds per tournament, 5 models (4 Claude), 0 direct cluster access (green).
4. Round steps: progress bar plus six cards (Calm, Attack, Detection, Repair, Back to green, Reveal); the active card cycles every 1.5 s and lifts.
5. Security: "Aucune IA ne touche au cluster." plus a list of referee verdicts (allowed / refused with reason) highlighted one after another.
6. "Construit avec" marquee: Claude, Rust, axum, kube-rs, Chaos Mesh, Prometheus, Argo CD, GitHub Actions, k3d, k6.
7. Dark CTA band (inverted colors) and footer.

### 6.3 New match — `02-new-match.dc.html`
1. Two side cards (Red · attack, Blue · defence). Each has an AI / Baseline segmented control.
   - AI: model list with radio rows: Claude Opus 5.5 ("Recommandé pour Blue"), Claude Sonnet 5.5 ("Équilibré"), Claude Haiku 5.5 ("Le plus rapide"), Claude Fable 5.2 ("Max · Ultra"), Local model (Ollama, "Hors ligne"). Each row shows a 3-bar speed indicator.
   - Baseline: Red random or Blue runbook, single selected row.
   - Defaults: Red = Sonnet 5.5, Blue = Opus 5.5.
2. Claude connection: three option cards — Plan API credits (recommended), Claude Code session (`claude -p`, uses plan limits), Local Ollama — with an explanatory note that changes with the selection.
3. Rules: rounds segmented control (5 / 10 / 20), max round duration 10 min, Blue budget 30 calls · 4 actions, eight fault toggles with their Chaos Mesh technique in mono.
4. Sticky-looking summary bar: "Red model vs Blue model · N rounds · about X h · estimated credits", primary "Lancer le match" → Live.

### 6.4 Live — `03-live.dc.html` (the main dashboard)

**Decided 2026-12-09 (#200).** The page answers one question first: what is each agent doing, with which commands, and why. The two agent cards, each holding the activity timeline of its side, are the main view, right under the header. The mockup's reasoning terminals and the "Recherches de Blue" block are merged into the timelines, and the other blocks are fewer and lower down. Rows, 16 px apart:

| Row | ≥ 1280 px | Below |
| --- | --- | --- |
| 1 | Header | Header |
| 2 | Red agent card, Blue agent card (equal columns) | One per row |
| 3 | Latency chart, service traffic map (380 px) | One per row |
| 4 | Arena, Claude usage card (380 px) | One per row |
| 5 | Rounds strip and Red's answer sheet | Same |

1. Header: live badge, tournament and matchup, "Manche 07 / 20", six-segment phase timeline (Calme, Attaque, Détection, Réparation, Retour au vert, Révélation), large mono clock "mm:ss sur 10:00", the Stop button.
2. Two agent cards:
   - Icon tile, side name, state line with colored dot ("Réfléchit…", "Enquête · 3 recherches", "Attend le retour au vert"), big score, model id in mono.
   - **Activity timeline** (`h3` "Activité", with the step count and the live dot at the right). A `--bg` inset, radius 12, 420 px high (520 px from 1280 px), that scrolls and stays at its newest step unless the reader scrolled up or opened an output ("Aller au plus récent · n nouveaux" brings it back). One step per tool call, oldest first: a `--sf` block, radius 10, with a 3 px rail in the side's color on its left:
     - meta line (12 px): round-clock time in mono, the kind tag (promql amber, k8s green, logs blue, declare red, action in the text color, unknown muted), the verdict pill (allowed green, refused or failed red, running and no result neutral), and at the right the points the step moved ("Blue +20 · Red +5", in the side colors) and the estimated model cost since the previous step (mono, muted);
     - the reason: what the agent wrote since its previous step, in the body font (13 px), as written;
     - the command line: a muted `$` and the command in Geist Mono 12.5 px, the same text as everywhere (`web/src/format/command.ts`); a refused command is struck through;
     - the result in mono 12 px, muted: the first three lines and "Tout afficher (n caractères de plus)"; a refusal says the guardrail and the referee's message in red; a failure is red.
     - A declaration replaces the result with four facts on a `--sf2` inset: "Diagnostic déclaré" (fault on service, 600), "Indices" (the reason Blue wrote), "D'après" (the observations since the previous declaration, at most four with their tags, then "et n observations antérieures"), "Note" (the grade pill, the attempt and the attempts left, or "en attente de l'arbitre").
     - After the last step, the latest thought: what the side wrote since, under "Réflexion" with the caret while the round is played, "Derniers mots" after; dashed border, no fill.
   - **Red's secrecy.** While its round is played Red's steps say only "Observe le cluster" or "Agit sur le cluster", their time and running / done / refused; their command, reason and result are fixed blocks. Its attack is a step at its time, tinted red, "Attaque lancée" with `type=███████ target=██████`; its thought is the masked line once it wrote or its model answered. Nothing of what is masked is in the DOM. When the round is finished every step shows in full, the attack shows its parameters, the fault and target in words and Red's reason, out of a blur (§5).
   - Footer stats: input tokens, output tokens, tool calls / 30 (Blue) or attacks (Red), actions / 4 or thinking time.
   - Under them, across the card after a 1 px `--bd` rule: "Coût de cette manche" with the amber "Estimation" badge, and the estimated cost of the side's model calls in the round at the right (Geist Mono 14 px). It starts at 0,00 $ with each round and moves with every `llm.usage` of the side; Red's is shown live, it is not secret. A screen reader hears "Red, coût estimé de cette manche, 0,42 $".
   - For a screen reader the timeline is a `role="log"` that does not read itself; a polite region next to it says one short sentence per change ("Blue a appelé promql.", a refusal with its guardrail, a failure, "Diagnostic noté partiel, 2 tentatives restantes."), several calls received together as one count, and for Red only "Red a lancé son attaque.". Visible-only parts carry their words for screen readers ("Pourquoi", "Commande", "Résultat", "Points").
3. Latency chart: p95 of the gateway with grid, amber threshold, Blue area fill, attack marker (red dashed), diagnosis marker (green dashed), moving head dot, legend.
4. Service traffic map: gateway → tasks → notifier, plus postgres under tasks; animated flow dots; the attacked edge turns red, dashed, slower, with a "+600 ms" label; three small cards with p95 per service.
5. The arena (§6.4.1), next to the usage card; from 1280 px its stage fills the height of the row.
6. Claude usage card: total round tokens with a Red/Blue split bar, monthly API credits bar ("X $ / 100 $"), three mini stats (this round, tournament, LLM calls). "Données d'exemple" badge until real data.
7. Rounds strip: 20 cells colored by winner, current one pulsing; Red's answer sheet chip ("Le corrigé de Red") blurred until revealed, with a "Dévoiler" button.

### 6.4.1 Live: the arena

The visual signature of the Live screen: Red and Blue, two hooded hackers face to face at their desks, the server rack between them. Not in the reference mockups; specified here.

**Placement.** Since #200, a card in row 4 of the Live screen, next to the usage card, below the agent cards (the main view); from 1280 px its stage fills the row (270 px at least). It was a card across the whole width between the header and the agent cards. Header: the card title "Arène" (15 px / 600) with the muted caption "· la baie prend la couleur du meneur", and at the right a small secondary button "Masquer" / "Afficher" with a chevron (`aria-expanded`, `aria-controls` on the stage). The choice is remembered per browser (`localStorage` key `chaos-arena:live-arena`, `shown` or `hidden`); the arena is shown by default, and a hidden arena loads and draws nothing. The stage is 200 px high on phones, 240 px from 768 px, at least 270 px from 1280 px; the camera frames the furniture and the rack at any width, the front of the platform may run off the bottom. The canvas is transparent: the card's `--sf` shows through in both themes.

**The scene.** Low poly and flat shaded, built in code from primitives: no model, texture or font is loaded. A round platform (`--bd`) inside a dashed ring (`--mu` at 55 %, the ring of the logo mark); the rack in the middle, dark in both themes, with seven servers, their lights, two light strips on its front edges and a beacon on top; on each side a chair, a desk, a keyboard and a monitor whose screen faces the hacker and a little the camera. Red sits on the left, Blue on the right. Hoodies, screens and pressed keys take `--re` and `--bl`; furniture and devices are neutrals mixed from `--tx`, `--mu`, `--bd`, `--sf2`. The colors are read from the tokens at run time and follow the theme.

**States.**

| Part | State | When | Shows |
| --- | --- | --- | --- |
| Hacker | Typing | Red: its turn (`attack`) until its attack is applied. Blue: the fault is active (`in_progress`) and it has started. Either side: within 2.5 s of any event of the side (text, model call, tool call or result; Red's attack) | Leans in, hands on the keyboard, keys light up in the side's color, lines of code scroll up its screen |
| Hacker | Resting | Otherwise; no round; the stream is not open | Sits back, hands on the lap, breathes slowly while a round is played |
| Hacker | Cheer | Round finished, won by the side | Both arms up, bounces for 2.6 s, then holds |
| Hacker | Slump | Round finished, won by the other side | Sunk in the chair, head down, arms hanging |
| Rack lights | Lead | Always | Blend in OKLab from a neutral light (`--bg` in light, `--tx` in dark) towards `--re` or `--bl` by the lead mix below; a glow in the leader's own color, on the floor and behind the rack, grows with the lead and is absent when level; the servers blink while a round is played |
| Rack | Attack | `red.attack` received, or the phase became `in_progress`, in the round on screen | The lights flash red-hot for 0.9 s and a red wave runs over the floor for 1.1 s. Not replayed for a page opened after the attack |
| Beacon | Health | — | `--gr` while healthy (before the attack, once the round is over); `--am`, pulsing, from the attack until the fault is found; `--am`, steady, while the service recovers; `--mu` without a round. The light theme lifts `--gr` and `--am` by 30 % towards `--bg` so they read as lamps |

**Lead mix.** From the tournament total (`score.updated`, `tournament`), the big numbers of the agent cards: that is what "leads on points" means to a spectator, it moves live with every score of the round, and it keeps its meaning from one round to the next, where the points of the round would start again from 0–0 and turn the rack neutral while the scoreboard says one side is far ahead. The lead is the gap as a share of the points scored (`(blue − red) / max(|blue| + |red|, 300)`, the floor of three rounds' worth keeping the first points of a tournament from swinging the rack), times 1.5, on an ease-out cubic curve: 538 to 412 (13 % ahead) lights the rack about half way to Blue's color, 700 to 300 nearly all the way, two thirds of the points or more all the way. The color the scene shows eases towards that mix (exponential, 450 ms time constant).

**Secrets.** The scene and its text alternative are built from public facts only: the phase, the winner, whether the attack landed, the tournament total, and whether each side is active. They never receive Red's text or its answer sheet (fault kind, target, intensity, justification), during the round or after. The lines on the screens are abstract bars.

**Motion and cost.** At most 30 frames a second, and only while something moves: a round being played, a color easing, a reaction. Nothing is drawn while the stage is off screen, the tab is hidden or the arena is hidden. The pixel ratio is capped at 1.5. Under `prefers-reduced-motion` nothing moves by itself (no typing, breathing, blinking, ring turn, flash or wave): each change of state is drawn once, in its final state.

**Fallback.** Where WebGL is not available, or only with what the browser reports as a major performance caveat (typically software rendering), or where the scene fails, the stage shows a still picture of the same composition in SVG, its rack lights mixed in CSS (`color-mix(in oklab, …)`) by the same lead mix, with the caption "Image fixe : la 3D n'est pas disponible dans ce navigateur." (12 px, `--mu`).

**Accessibility.** The stage is `role="img"`, named by a description of what it shows, for example "Blue mène 538 à 412 : la baie s'allume en bleu. Red se repose. Blue tape au clavier. L'attaque a porté : une panne est active." The canvas is hidden from assistive technology and is not a focus stop; touch scrolls the page over it.

**Loading.** The 3D code (Babylon.js) is a chunk of its own, downloaded the first time the arena is shown on the Live screen, never by another screen, and from the app's own origin only.

### 6.5 Results — `04-results.dc.html`
Header with tournament info and a sample-data badge; segmented tabs per matchup (Red IA contre Blue IA, Blue IA contre runbook, Red IA contre aléatoire); the question each matchup answers; four KPI cards; paired bars per fault type (series A blue, series B muted) animating on tab change; "À retenir" (key takeaways) list with colored dots and a CTA to a lost round's replay; full table per fault (resolved, median detection, correct diagnosis, MTTR, advantage pill).

### 6.6 Replay — `05-replay.dc.html`
Back link; title "Pourquoi Blue a perdu cette manche" with winner and fault pills; player card (previous, play/pause, next, "Étape n sur N", time / 10:00, progress bar, clickable step pills colored by actor); step detail card (actor chip, verdict pill green or red, title, agent reasoning, a code panel with the call sent to the referee and its result); side cards "Points à cette étape" (two animated bars) and "Analyse" (what went wrong and the prompt fix). Play advances every 1.8 s.

### 6.7 Usage — `06-usage.dc.html`
Header with "Consommation Claude · crédits API du forfait" and period segmented control (Cette manche, Ce tournoi, Ce mois-ci); four KPI cards (tokens consumed with live dot and count-up, credits used, tokens per won round, current rate with a moving sparkline); stacked token chart Red/Blue over the period with a left-to-right reveal; model donut (Opus, Sonnet, Haiku) with legend and roles, each model with its estimated cost at the right of its role line, split by side ("Red 0,05 $ · Blue 0,22 $") when both sides called it, and an "Estimation" badge by the title; budget card (credit ring: with the prepaid credits the referee is told, the share used, "0,61 $ utilisés sur 200 $ depuis le 8 déc.", what is left, then the spending per day and the rounds left at the average cost of a round, and a note that the bill is the one in the Claude Console; without them, the credits of the month, the end-of-month projection bar and a note that credits do not roll over); "Efficacité de Blue par modèle" bars (tokens per solved round, lower is better); recent calls list rotating, each call with its tokens then its estimated cost, an "Estimation" badge by the title; per-round table with stacked Red/Blue volume bars, cost and winner pill.

## 7. Responsive behavior

- ≥ 1280 px: layouts as in the references.
- 768–1279 px: two-column rows wrap to one column; sidebar stays.
- < 768 px: sidebar becomes a top block, cards full width, tables scroll horizontally inside their card, terminals keep a fixed height.

## 8. Data mapping

Each screen reads the referee API listed in `ROADMAP.md` (M3-13 live stream, M3-15 read API). Event-to-UI mapping:

| Event | UI |
| --- | --- |
| `round.opened`, `round.phase`, `round.finished` | Phase timeline, clock, rounds strip; the arena's poses and beacon |
| `red.attack` | Red card (masked until finished), answer sheet; the arena's flash (that it happened, not what it was) |
| `agent.text` | The reason of the side's next step and its latest thought in the activity timeline (Red's sealed until finished); the arena's typing (that a side writes, not what) |
| `tool.call`, `tool.result` | Steps of the activity timeline (Red's masked until finished), counters; the arena's typing |
| `llm.usage` | Token counters and cost of the agent cards, the cost of the next step in the timeline, usage card, usage page; the arena's typing; Red's masked thought |
| `slo.sample` | Latency chart, traffic map, per-service p95 |
| `score.updated` | Scores everywhere; the color of the arena's rack; the points of the step it follows in the timeline (a change right after a call or result, before any SLO reading) |
