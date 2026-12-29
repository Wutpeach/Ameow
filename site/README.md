# Ameow Site

Astro + Starlight documentation site for Ameow.

## Commands

```bash
npm ci
npm run dev
npm run build
npm run preview
```

Building the documentation site requires Node.js 22.23.4 or newer. The root docs deploy workflow uses Node 22.23.4.

The site is managed from the main Ameow repository and deployed to GitHub Pages at:

```text
https://wutpeach.github.io/Ameow/
```

GitHub Pages must be configured to use GitHub Actions as the source.

## Manual structure

Use the same topics in both languages. Keep product instructions in the present
tense and version history in the Changelog. Add each new entry to both languages
and the Changelog sidebar in `astro.config.mjs`. Keep historical entries intact.

The homepage and both installation guides import `src/data/downloads.mjs`.
After verifying the public release, update the version there and match the
actual asset names, including the aria2 source archive. Keep the existing
links until their replacements are downloadable. The READMEs use the stable
GitHub releases/latest page. Run `npm run build` to check the generated links.

Use the existing manual illustrations where they explain an action. Keep
infrequent details in context instead of adding a page for each state or error.
Remove obsolete source pages so Pagefind does not retain them in search. Only
current topics get targeted redirects, configured in `astro.config.mjs`.
The build checks local references and the required manual figures.
