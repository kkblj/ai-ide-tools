import React from 'react';
import { createRoot } from 'react-dom/client';
import { CliAccountsPage } from '../../src/pages/CliAccountsPage';
import { CLI_PLATFORM_IDS, type CliAccount, type CliPlatformId } from '../../src/types/cliAccounts';

const accounts: CliAccount[] = [];
let current: string | null = null;
let failLaunch = false;
const calls: { command: string; args: Record<string, any> }[] = [];
(window as any).fixture = { calls, accounts, failLaunch: () => { failLaunch = true; } };
(window as any).__TAURI_INTERNALS__ = { invoke: async (command: string, args: Record<string, any>) => {
  calls.push({ command, args });
  if (command === 'cli_accounts_list') return { accounts: accounts.filter((a) => a.platform === args.platform), currentAccountId: current, executable: 'C:\\Clients\\cli.exe', configuredExecutable: '' };
  if (command === 'cli_accounts_create') {
    const account: CliAccount = { id: crypto.randomUUID(), name: args.name, platform: args.platform, source: args.api ? 'api_key' : 'login', createdAt: 1795737600, lastUsed: null, profileDir: `C:\\Cockpit\\profiles\\${crypto.randomUUID()}`, credentialStatus: args.api ? 'detected' : 'pending' };
    accounts.push(account); return account;
  }
  if (command === 'cli_accounts_launch') { if (failLaunch) { failLaunch = false; throw new Error('测试：终端启动失败'); } current = args.accountId; return; }
  if (command === 'cli_accounts_rename') { accounts.find((a) => a.id === args.accountId)!.name = args.name; return; }
  if (command === 'cli_accounts_delete') { accounts.splice(accounts.findIndex((a) => a.id === args.accountId), 1); return; }
  throw new Error(`Unexpected command: ${command}`);
} };

function Fixture() {
  const [platform, setPlatform] = React.useState<CliPlatformId>('gemini');
  return <><nav>{CLI_PLATFORM_IDS.map((id) => <button key={id} onClick={() => setPlatform(id)}>{id}</button>)}</nav><CliAccountsPage key={platform} platform={platform} /></>;
}
createRoot(document.getElementById('root')!).render(<Fixture />);
