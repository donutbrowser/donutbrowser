# donutbrowser

The Python client of [Donut Browser](https://donutbrowser.com), an open-source anti-detect browser for macOS, Windows and Linux. Each browser profile has its own fingerprint, cookies and proxy or VPN.

The client talks to the local API of the Donut app on the same computer. It needs Python 3.10 or newer and has no dependencies.

```bash
pip install donutbrowser
```

## Before you start

1. [Install Donut Browser](https://donutbrowser.com/docs/install), open it and accept the terms.
2. In Donut, open Integrations > Local API, turn on "Enable local API server" and copy the token.
3. Put the token into the environment as `DONUT_API_KEY`, or pass it as `token`.

You can list, create and change profiles and proxies on every plan. To start a browser from code, you need Pro, Team or Enterprise. See the [prices](https://donutbrowser.com/pricing).

## Use

```python
from donutbrowser import DonutClient

with DonutClient() as client:
    profile = client.list_profiles()["profiles"][0]
    with client.run(profile["id"], url="https://example.com", headless=True) as session:
        print(session.cdp_url)
        print(client.agent_perceive(profile["id"])["text"])
```

`run` stops the browser at the end of the block, also after an error. Playwright and Puppeteer can connect to `session.cdp_url`.

Each method is one request to one documented endpoint, and each documented status has its own error class. The [SDK documentation](https://github.com/donutbrowser/donutbrowser/blob/main/sdk/README.md) has all of them, and the [API reference](https://donutbrowser.com/docs/rest-api) has every endpoint.

The npm package [`donutbrowser`](https://www.npmjs.com/package/donutbrowser) has the same client for Node.js and the `donut` command for the terminal.

## Tests

```bash
pip install -e ".[dev]"
pytest
```

The tests run against a stand-in server on this computer and need no app.
