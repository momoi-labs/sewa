import { Card, CodeBlock } from '@momoi-labs/kiso-react';

export function PinGuide() {
  return (
    <Card className="summary-card stack">
      <div className="stack-xs">
        <h2 className="t-h3">Pin your passkey on each host</h2>
        <p className="muted">
          A host trusts a passkey only after you pin it there, so the controller alone can never add a signer.
        </p>
      </div>
      <div className="pin-commands">
        <div className="stack-xs">
          <p className="t-caps">Linux</p>
          <CodeBlock terminal code="sudo sewa-agent pin --from-controller" copy="Command for Linux" />
        </div>
        <div className="stack-xs">
          <p className="t-caps">macOS</p>
          <CodeBlock
            terminal
            code="sudo -H -u <agent-user> sewa-agent pin --from-controller"
            copy="Command for macOS"
          />
          <p className="muted">
            <code>&lt;agent-user&gt;</code> is the admin user chosen at install, <code>$SUDO_USER</code> by default.
          </p>
        </div>
      </div>
    </Card>
  );
}
