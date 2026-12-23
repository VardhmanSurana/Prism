# Prism Relay

A deliberately dumb reverse tunnel. A Prism server on a home network dials
**out** to the relay and holds a WebSocket open; a remote client (a phone off
Wi-Fi, a browser anywhere) posts an encrypted request to the relay and gets
the encrypted answer streamed back. No inbound port is opened on the home
network.

The relay never decrypts a frame, never sees a path, a session token or a
photo, and keeps no state on disk.

## Two independent secrets

| Secret | Who knows it | What it does |
|---|---|---|
| `PRISM_RELAY_TOKEN` | relay, home server, remote clients | Authenticates the WebSocket tunnel and the client's HTTP request to the relay. |
| `PRISM_RELAY_SECRET` | home server, remote clients — **never the relay** | Derives the end-to-end key. `client_auth = hex(SHA256("prism-relay-auth-v1:" ‖ secret))` proves pairing without revealing the secret. |

Every frame is encrypted with AES-256-GCM under
`SHA256("prism-relay-e2e-v1:" ‖ secret)` and bound to
`prism-relay-v2|<device>|<request-id>|<sequence>` as AAD, so a frame cannot
be replayed under a different request, device or sequence.

## Run it

```bash
openssl rand -hex 32          # the relay token
docker build -t prism-relay .
docker run -d --name prism-relay \
  -e PRISM_RELAY_TOKEN="<token>" \
  -p 127.0.0.1:8270:8270 \
  prism-relay
```

Or with compose:

```bash
cp docker-compose.yml .
echo "PRISM_RELAY_TOKEN=$(openssl rand -hex 32)" > .env
docker compose up -d
```

### Environment

| Variable | Required | Default | Meaning |
|---|---|---|---|
| `PRISM_RELAY_TOKEN` | yes | — | Shared relay token. The relay refuses to start without it. |
| `PRISM_RELAY_PORT` | no | `8270` | Listening port. |
| `RUST_LOG` | no | `prism_relay=info` | Log filter. |

## TLS

The relay speaks plain HTTP and WebSocket. Put a TLS terminator in front of
it — Caddy is the shortest path:

```caddy
relay.example.com {
    reverse_proxy 127.0.0.1:8270
}
```

The home server then connects with `wss://relay.example.com`. TLS protects
the hop between the client and the relay; the E2E encryption protects the
content end to end, so the relay operator still cannot read your data.

## Wire protocol

Home server → relay (WebSocket upgrade):

```
GET /relay/connect?device=<id>&token=<relay_token>&client_auth=<hex sha256>
```

Relay → home server (JSON text frames):

```json
{ "type": "request", "id": "<uuid>", "body": "<base64 nonce||ciphertext>" }
{ "type": "response_start", "id": "<uuid>", "body": "<base64>" }
{ "type": "response_chunk", "id": "<uuid>", "body": "<base64>", "final_chunk": true }
```

Remote client → relay:

```
POST /relay/<device>
x-prism-relay-token: <relay_token>
x-prism-relay-auth: <hex sha256 of the E2E secret>
x-prism-relay-request-id: <uuid chosen by the client>
body: nonce || ciphertext of the request envelope
```

The request id is part of the AAD of every frame, so the relay carries the
client's id into the tunnel instead of inventing one — otherwise the home
server's answer would be sealed under an AAD the client cannot reproduce.
A client that omits the header still gets routed, but its response cannot
be decrypted; every real client sends it.

Relay → remote client: `200 application/octet-stream`, a sequence of
length-prefixed (u32 big-endian) `nonce || ciphertext` frames — one
`response_start` envelope followed by `response_chunk` frames.

## Endpoints

| Endpoint | Purpose |
|---|---|
| `GET /health` | Liveness probe. |
| `GET /relay/connect` | WebSocket upgrade for a home server tunnel. |
| `POST /relay/<device>` | Client request forwarding. |

## Guards

* A home server with the wrong token is refused with `401`.
* A `client_auth` that is not a 64-character hex digest is refused with `400`.
* A client with the right relay token but a secret that does not match the
  paired device is refused with `401`.
* A client with no relay token at all is refused with `401`.
* A request for a device with no live tunnel gets `502` rather than hanging.
* A request whose id is already in flight gets `409` instead of hijacking
  the other request's response stream.
* Request and frame sizes are capped (`MAX_REQUEST_BODY`, `MAX_FRAME_BODY`).

## Interoperability

`docs/relay-test-vectors.json` holds fixed vectors for the key derivation,
the `client_auth` digest, the AAD format and one sealed frame. The Rust
backend, the browser client and the mobile client each assert the same
values, so a change to the format in one place fails the others.
