import json
import sys
from pathlib import Path

root = Path(__file__).resolve().parents[1]
source = root / "infra/compose/keycloak/ticketing-realm.json"
output = Path(sys.argv[1])
realm = json.loads(source.read_text(encoding="utf-8"))

# Enable the password grant only in the realm imported by E2E tests (L23).
client = next(client for client in realm["clients"] if client["clientId"] == "ticketing-cli")
client["directAccessGrantsEnabled"] = True

output.mkdir(parents=True, exist_ok=True)
(output / "ticketing-realm.json").write_text(
    json.dumps(realm, indent=2) + "\n",
    encoding="utf-8",
)