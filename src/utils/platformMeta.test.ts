import assert from 'node:assert/strict';
import { existsSync, statSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import test from 'node:test';
import { loadHookModule } from '../../tests/helpers/reactHookHarness';
import { CLI_PLATFORM_IDS, CLI_PLATFORMS, isCliPlatform, type CliPlatformId } from '../types/cliAccounts';

const stubIcon = (name: string) => {
  const Icon = ({ size }: { size?: number }) => ({ name, size });
  Object.defineProperty(Icon, 'name', { value: name });
  return Icon;
};

const EXPECTED_CLI_ICONS: Record<CliPlatformId, string> = {
  gemini: 'GeminiIcon',
  opencode: 'OpenCodeIcon',
  openclaw: 'OpenClawIcon',
  hermes: 'HermesIcon',
  kimi: 'KimiIcon',
  pi: 'PiIcon',
  omp: 'OmpIcon',
};

const ASSET_FILES = [
  '../assets/icons/gemini.svg',
  '../assets/icons/openclaw.svg',
  '../assets/icons/hermes.png',
  '../assets/icons/kimi.svg',
  '../assets/icons/pi.svg',
  '../assets/icons/omp.svg',
];

test('every CLI platform renders its dedicated brand icon component with requested size', () => {
  const h = loadHookModule(new URL('./platformMeta.tsx', import.meta.url), {
    'lucide-react': { Github: stubIcon('Github') },
    '../types/cliAccounts': { CLI_PLATFORMS, isCliPlatform },
    '../components/icons/AntigravityIcon': { AntigravityIcon: stubIcon('AntigravityIcon') },
    '../components/icons/AntigravityIdeIcon': { AntigravityIdeIcon: stubIcon('AntigravityIdeIcon') },
    '../components/icons/CodexIcon': { CodexIcon: stubIcon('CodexIcon') },
    '../components/icons/ClaudeIcon': { ClaudeIcon: stubIcon('ClaudeIcon') },
    '../components/icons/WindsurfIcon': { WindsurfIcon: stubIcon('WindsurfIcon') },
    '../components/icons/KiroIcon': { KiroIcon: stubIcon('KiroIcon') },
    '../components/icons/CursorIcon': { CursorIcon: stubIcon('CursorIcon') },
    '../components/icons/GrokIcon': { GrokIcon: stubIcon('GrokIcon') },
    '../components/icons/CodebuddyIcon': { CodebuddyIcon: stubIcon('CodebuddyIcon') },
    '../components/icons/QoderIcon': { QoderIcon: stubIcon('QoderIcon') },
    '../components/icons/TraeIcon': {
      TraeCnIcon: stubIcon('TraeCnIcon'),
      TraeIcon: stubIcon('TraeIcon'),
      TraeSoloCnIcon: stubIcon('TraeSoloCnIcon'),
      TraeSoloIcon: stubIcon('TraeSoloIcon'),
    },
    '../components/icons/WorkbuddyIcon': { WorkbuddyIcon: stubIcon('WorkbuddyIcon') },
    '../components/icons/MinimaxCodeIcon': { MinimaxCodeIcon: stubIcon('MinimaxCodeIcon') },
    '../components/icons/ZedIcon': { ZedIcon: stubIcon('ZedIcon') },
    '../components/icons/ZcodeIcon': { ZcodeIcon: stubIcon('ZcodeIcon') },
    '../components/icons/T3CodeIcon': { T3CodeIcon: stubIcon('T3CodeIcon') },
    '../components/icons/DeepSeekIcon': { DeepSeekIcon: stubIcon('DeepSeekIcon') },
    '../components/icons/DoubaoIcon': { DoubaoIcon: stubIcon('DoubaoIcon') },
    '../components/icons/GeminiIcon': { GeminiIcon: stubIcon('GeminiIcon') },
    '../components/icons/OpenCodeIcon': { OpenCodeIcon: stubIcon('OpenCodeIcon') },
    '../components/icons/OpenClawIcon': { OpenClawIcon: stubIcon('OpenClawIcon') },
    '../components/icons/HermesIcon': { HermesIcon: stubIcon('HermesIcon') },
    '../components/icons/KimiIcon': { KimiIcon: stubIcon('KimiIcon') },
    '../components/icons/PiIcon': { PiIcon: stubIcon('PiIcon') },
    '../components/icons/OmpIcon': { OmpIcon: stubIcon('OmpIcon') },
  });

  for (const platformId of CLI_PLATFORM_IDS) {
    const element = h.exports.renderPlatformIcon(platformId, 16);
    assert.ok(element, `expected icon element for ${platformId}`);
    assert.equal(element.type.name, EXPECTED_CLI_ICONS[platformId]);
    assert.equal(element.props.size, 16);
  }
});

test('all static CLI platform icon assets exist and are non-empty', () => {
  for (const relativePath of ASSET_FILES) {
    const filePath = fileURLToPath(new URL(relativePath, import.meta.url));
    assert.equal(existsSync(filePath), true, `missing asset ${relativePath}`);
    assert.ok(statSync(filePath).size > 0, `empty asset ${relativePath}`);
  }
});
