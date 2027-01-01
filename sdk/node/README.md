# donutbrowser

The `donut` command and the Node.js client of [Donut Browser](https://donutbrowser.com), an open-source anti-detect browser for macOS, Windows and Linux. Each browser profile has its own fingerprint, cookies and proxy or VPN.

Both talk to the local API of the Donut app on the same computer. They need Node.js 22 or newer and have no runtime dependencies.

## Before you start

1. [Install Donut Browser](https://donutbrowser.com/docs/install), open it and accept the terms.
2. In Donut, open Integrations > Local API, turn on "Enable local API server" and copy the token.
3. Put the token into the environment as `DONUT_API_KEY`.

You can list, create and change profiles and proxies on every plan. To start a browser from the command or from code, you need Pro, Team or Enterprise. Tasks for Donut's agent need Solo or higher and cost credits. See the [prices](https://donutbrowser.com/pricing).

## The donut command

```bash
npx -y donutbrowser check
```

`check` lists what the setup still needs. After `npm install -g donutbrowser`, the command is `donut`:

```bash
PROFILE=$(donut create agent-test --temporary | jq -r .profile.id)
donut run "$PROFILE" --url https://example.com
donut read "$PROFILE"
donut stop "$PROFILE"
```

`run` prints the DevTools port, which Playwright and Puppeteer can connect to. `read` prints the text and the elements of the open page.

Donut's own agent can do a job in many profiles and answer with a table:

```bash
donut task give "Read the open orders." --tag shop --column Orders:number --most-credits 100 --wait
```

The command asks no questions and answers in JSON, so scripts and coding agents can use it. `donut init` writes a skill for Claude Code and other agents into the project, and `donut instructions` prints the [guide](https://github.com/donutbrowser/donutbrowser/blob/main/sdk/node/GUIDE.md) that they follow. `donut --help` lists all commands.

## The client

```bash
npm install donutbrowser
```

```ts
import { DonutClient } from "donutbrowser";

const client = new DonutClient();
const { profiles } = await client.listProfiles();

await client.withProfile(profiles[0].id, { url: "https://example.com" }, async (session) => {
  console.log(session.cdpUrl);
  const page = await client.agentPerceive(session.profileId);
  console.log(page.text);
});
```

`withProfile` stops the browser at the end, also after an error. Each documented status has its own error class. The [SDK documentation](https://github.com/donutbrowser/donutbrowser/blob/main/sdk/README.md) has all of them, and the [API reference](https://donutbrowser.com/docs/rest-api) has every endpoint.

There is a [Python client](https://pypi.org/project/donutbrowser/) with the same methods.

## License

AGPL-3.0
