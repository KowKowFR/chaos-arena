# Chaos Arena

Red vs Blue on Kubernetes: Red injects faults, Blue detects and fixes them, a Rust referee scores every round and streams it to a web UI. See [ROADMAP.md](ROADMAP.md) for the milestones and issues.

## Design

The web UI follows the specification in [design/DESIGN.md](design/DESIGN.md): principles, tokens, components, motion and every screen.

| Path | Content |
| --- | --- |
| [`design/DESIGN.md`](design/DESIGN.md) | UI/UX specification |
| [`design/tokens.css`](design/tokens.css) | Colors for light and dark themes, radii, easing, fonts, motion classes |
| [`design/logo/`](design/logo) | Logo mark and lockups as SVG |
| [`design/reference/`](design/reference) | Mockup sources of each screen, to port to React components and never to ship |

## Container images

One `Dockerfile` builds the six Rust binaries, chosen with a build argument:

```sh
docker build --build-arg BIN=notifier --tag chaos-arena-notifier .
```

See [docs/container-images.md](docs/container-images.md) for the other commands, the build arguments and what the images guarantee, and [docs/release.md](docs/release.md) for how a merge to `main` is released and deployed.

## License

[MIT](LICENSE)
