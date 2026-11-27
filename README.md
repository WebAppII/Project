# M3 - Test locali

Esegui i comandi da PowerShell nella root del repository. Le credenziali in
`.env.example` sono solo per sviluppo locale.

## Test automatici

Seleziona Java 17 per i test Gradle:

```powershell
$env:JAVA_HOME = [Environment]::GetEnvironmentVariable('JAVA_HOME', 'User')
$env:PATH = "$env:JAVA_HOME\bin;$env:PATH"
& "$env:JAVA_HOME\bin\java.exe" -version
```

Poi esegui i test JVM e Rust:

```powershell
Push-Location services\catalogue
.\gradlew.bat test --no-daemon
Pop-Location

Push-Location services\payments
.\gradlew.bat test --no-daemon
Pop-Location

cargo test --locked --manifest-path services\inventory-orders\Cargo.toml
cargo test --locked --manifest-path services\notifications\Cargo.toml
cargo test --locked --manifest-path services\ticketing\Cargo.toml
```

Notifications e Ticketing al momento non hanno test, ma `cargo test` ne verifica
la compilazione.

## Avvio dello stack

```powershell
docker compose --env-file .env.example -p m3-demo -f infra/compose/compose.yaml up --build -d
docker compose -p m3-demo -f infra/compose/compose.yaml ps
```

Attendi che i servizi risultino `healthy`, poi controlla:

```powershell
(Invoke-RestMethod 'http://localhost:8081/actuator/health').status
(Invoke-RestMethod 'http://localhost:8082/health').status
(Invoke-RestMethod 'http://localhost:8080/realms/ticketing/.well-known/openid-configuration').issuer
docker compose -p m3-demo -f infra/compose/compose.yaml exec -T catalogue `
  curl -fsS http://inventory-orders:8082/health
```

I due health check devono restituire `UP`; l'issuer deve terminare con
`/realms/ticketing` e il comando nel container deve restituire `UP`.

## Suite E2E

Con lo stack attivo, da PowerShell installa le dipendenze ed esegui i test:

```powershell
python -m venv .venv-e2e
.\.venv-e2e\Scripts\python.exe -m pip install -r tests\requirements.txt
.\.venv-e2e\Scripts\python.exe -m pytest -v tests\e2e.py
```

La suite verifica prima subject e ruoli dei token Keycloak, poi prova
pubblicazione di sessioni, posti, prenotazioni e 50 richieste concorrenti sullo
stesso posto. Il test di token puo' essere eseguito da solo:

```powershell
$env:KEYCLOAK_URL = 'http://localhost:8080'
.\.venv-e2e\Scripts\python.exe -m pytest -v tests\e2e.py::test_keycloak_user_tokens_include_subject_and_roles
```

Su Linux/CI si puo' usare `bash tests/run-e2e.sh`.

## Verifica dei permessi

La rotta `PUT /internal/sessions/ses_demo/inventory` deve rispondere `401`
senza token, `403` con il token read-only e `501` con il token Catalogue. Il
`501` indica che autenticazione e ruolo sono accettati, ma il provisioning non
e' implementato: quindi la suite E2E dell'acquisto non puo' ancora passare
completamente e non dimostra un acquisto end-to-end. Il realm locale include il
client `ticketing-cli`, gli utenti `organiser`/`customer` e i ruoli necessari;
un mapper dedicato aggiunge `sub` ai token lightweight emessi da Keycloak 26.
La suite verifica subject e ruoli prima dei flussi E2E. Il provisioning e gli
endpoint di prenotazione restano da implementare per completare l'acquisto.

## Arresto

```powershell
docker compose -p m3-demo -f infra/compose/compose.yaml down
```

Non aggiungere `-v` se vuoi conservare i database locali.
