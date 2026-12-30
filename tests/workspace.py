"""Offline UI smoke tests. Run with Python 3 and Edge (no running game required)."""
from pathlib import Path
import html
import os
import re
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
EDGE = Path(os.environ.get('PROGRAMFILES(X86)', r'C:\Program Files (x86)')) / 'Microsoft/Edge/Application/msedge.exe'
SCRIPT = r'''
  const errors = [];
  window.addEventListener('error', e => errors.push(e.message + ' line ' + e.lineno));
  window.addEventListener('unhandledrejection', e => errors.push(String(e.reason)));
  window.addEventListener('load', async () => {
    const q = selector => document.querySelector(selector);
    const click = async selector => {
      if (!q(selector)) throw new Error('Missing ' + selector + ' in ' + STORE.workspace + ': ' + q('#main').innerText.slice(0,350));
      q(selector).click(); await Promise.resolve();
    };
    const change = async (selector, value) => {
      const el = q(selector);
      el.value = value;
      el.dispatchEvent(new Event('input'));
      el.dispatchEvent(new Event('change'));
      await Promise.resolve();
    };
    let passed = 0;
    const check = (value, label) => { if (!value) throw new Error(label); passed++; };
    try {
      const [lang, theme, screenshot] = location.search.slice(1).split(',');
      await sendCmd('updateGlobal', {patch:{language:lang, theme}});
      check(document.documentElement.lang === lang, 'language');
      check(document.documentElement.dataset.theme === theme, 'theme');
      const main = q('#main');
      check(q('#navigation').children.length === 6, 'navigation');
      for (const w of WORKSPACES) {
        setWorkspace(w.id);
        check(q('#main h1') && q('#navigation [aria-current]'), w.id + ' heading');
        const ids = Array.from(document.querySelectorAll('[id]'), el => el.id);
        check(new Set(ids).size === ids.length, w.id + ' duplicate IDs');
        for (const sel of ['#main','#topbar','#status']) {
          const el = q(sel);
          check(el.scrollWidth <= el.clientWidth + 1, w.id + ' overflow ' + sel + ': ' + el.scrollWidth + '/' + el.clientWidth);
        }
      }
      if (screenshot) {
        if (screenshot === 'empty') { STORE.state.clients = []; setWorkspace('deck'); }
        else {setWorkspace(screenshot); if (screenshot==='labels') await click('[data-edit-layer=system]');}
      } else {
        await click('#navigation [data-ws=previews]');
        await click('.subnav [data-ws=labels]');
        await click('[data-edit-layer=system]');
        check(!q('[data-text-layer=system]').hidden, 'system page');
        await change('#font-system','Tahoma');
        await change('[data-text-layer=system] [data-style=fontSize]',15);
        await click('[data-text-layer=system] [data-browse-font]');
        check(q('dialog[open] [data-font]'), 'font list');
        q('dialog').close();
        await click('[data-align-text]');
        check(q('#font-system').value === 'Tahoma' && q('#font-title').value !== 'Tahoma','style independence');
        await click('.subnav [data-ws=regions]');
        const docks = () => STORE.state.profile.regions;
        const last = () => docks().at(-1);
        const initial = JSON.stringify(docks());
        check(q('#dockBatch').getBoundingClientRect().bottom <= main.getBoundingClientRect().bottom, 'grouping visible');
        await click('#dockBatch');
        check(last().clients.length === 3 && STORE.state.profile.regionsEnabled,'batch create');
        check(docks().flatMap(r=>r.clients).length === 3,'one dock per client');
        const x = last().x;
        const box = q('.region-box.selected');
        box.dispatchEvent(new PointerEvent('pointerdown',{clientX:100,clientY:100}));
        window.dispatchEvent(new PointerEvent('pointermove',{clientX:130,clientY:120}));
        const tick = deepClone(DEMO.snapshot);
        tick.runtime.uptimeSec++;
        applyIncomingSnapshot(tick);
        check(box.isConnected && last().x === x && Number(q('#regX').value) > x,'telemetry during drag');
        window.dispatchEvent(new PointerEvent('pointercancel'));
        check(last().x === x && Number(q('#regX').value) === x,'cancel drag');
        q('.region-box.selected').dispatchEvent(new PointerEvent('pointerdown',{clientX:100,clientY:100}));
        window.dispatchEvent(new PointerEvent('pointermove',{clientX:130,clientY:120}));
        window.dispatchEvent(new PointerEvent('pointerup'));
        await Promise.resolve();
        check(last().x > x, 'drag');
        await change('#regX',-800);
        check(last().x === -800, 'secondary monitor');
        await click('#undoLayout');
        check(last().x>x, 'undo coordinates');
        await click('#undoLayout');
        check(last().x===x,'undo drag');
        await click('#undoLayout');
        check(JSON.stringify(docks())===initial, 'undo assignment');
        await change('#dockSource','1');
        await click('#dockBatch');
        check(last().clients.length===2, 'cycle group');
        await click('[data-reg-client]');
        check(last().clients.length===1, 'remove member');
        await click('#btnAddRegion');
        check(!last().clients.length,'empty dock');
        const prev = docks().at(-2);
        check(last().x >= prev.x+prev.width || last().x+last().width <= prev.x || last().y >= prev.y+prev.height || last().y+last().height <= prev.y, 'separate new groups');
        await click('[data-reg-client]');
        check(last().clients.length===1, 'select member');
        await click('#btnDeleteRegion');
        check(docks().length===3,'remove dock');
        await click('#navigation [data-ws=hotkeys]');
        await click('.subnav [data-ws=shortcuts]');
        await click('#btnRecLogin');
        window.dispatchEvent(new KeyboardEvent('keydown',{key:'F6',code:'F6'}));
        await Promise.resolve();
        check(STORE.state.profile.cycleLoginHotkey==='F6', 'recording');
        await click('#navigation [data-ws=performance]');
        await click('[data-fps-preset="focused:144"]');
        check(STORE.state.profile.fps.focused===144, 'FPS preset');
        await click('.subnav [data-ws=combat]');
        await click('#btnEditLabels');
        check(q('#font-system').value==='Tahoma','remembered font');
        await click('#navigation [data-ws=appearance]');
        await click('[data-pick-theme=light]');
        check(document.documentElement.dataset.theme==='light','theme change');
        await click('#pfMenuBtn');
        const count = q('#menuOrderList').children.length;
        await click('#btnAddMenuDiv');
        check(q('#menuOrderList').children.length===count+1,'menu edit');
        await click('#profileTriggerBtn');
        await click('[data-switch-profile="炸鱼"]');
        check(STORE.state.profile.name==='炸鱼' && !q('#profileDropdown.open'),'profile');
        check(!STORE.state.canUndoLayout, 'undo resets with profile');
        await click('#openPaletteBtn');
        await change('#paletteInput','字体');
        q('#paletteInput').dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true}));
        check(STORE.workspace==='labels','search');
        await click('#navigation [data-ws=deck]');
        await click('#deckRegionOverlayBtn');
        check(STORE.workspace==='regions' && q('#dockBatch'),'group shortcut');
        await click('#navigation [data-ws=deck]');
        const pinned = STORE.state.profile.alwaysOnTop;
        await click('[data-profile-setting=alwaysOnTop]');
        check(STORE.state.profile.alwaysOnTop!==pinned,'quick switch');
        await click('#toggleAllThumbsBtn');
        check(STORE.state.allThumbnailsHidden,'hide all');
        await click('#langToggleBtn');
        check(document.documentElement.lang!==lang,'language switch');
      }
      await new Promise(resolve => setTimeout(resolve, 120));
      check(!errors.length, errors.join('; '));
      document.body.dataset.result = `PASS ${passed}`;
    } catch (e) { document.body.dataset.result = `FAIL ${e.message} ${e.stack}`; }
  });
'''


def run(cases):
    with tempfile.TemporaryDirectory(prefix='eve-next-test-') as tmp:
        work = Path(tmp)
        page = work / 'test.html'
        source = (ROOT / 'ui/index.html').read_text(encoding='utf-8')
        source = source.replace('orbit.webp', (ROOT / 'ui/orbit.webp').as_uri())
        page.write_text(source.replace('  const initHash =', SCRIPT + '\n  const initHash ='), encoding='utf-8')
        for case in cases:
            size, lang, theme, *shot = case.split(':')
            args = [str(EDGE), '--headless=new', '--disable-gpu', '--no-first-run', '--disable-background-networking',
                    '--disable-extensions', '--no-default-browser-check', '--user-data-dir='+str(work/'profile'),
                    '--force-device-scale-factor=1', '--window-size='+size.replace('x',','), '--virtual-time-budget=1200', '--dump-dom']
            if shot:
                out = ROOT/'rust/target'/('ui-'+case.replace(':','-')+'.png')
                out.parent.mkdir(exist_ok=True, parents=True)
                args.append('--screenshot='+str(out))
            args.append(page.as_uri()+'?'+','.join([lang, theme]+shot))
            run = subprocess.run(args, capture_output=True, timeout=40, check=True)
            result = re.search(r'data-result="([^"]+)"',run.stdout.decode('utf8','replace'))
            message = html.unescape(result[1]) if result else 'No result: '+run.stderr.decode('utf8','replace')[-500:]
            print(case, message, flush=True)
            if not message.startswith('PASS'):
                raise SystemExit(1)


if __name__ == '__main__':
    run(sys.argv[1:] or ['1240x790:zh-CN:tactical','980x620:en:light','800x540:zh-CN:aurora','980x620:zh-CN:obsidian'])
