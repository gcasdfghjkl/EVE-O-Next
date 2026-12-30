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
        const preset = () => STORE.state.profile.cycleGroups[0].clients;
        const original = preset().slice();
        STORE.state.clients.reverse();
        renderWorkspace(false);
        check(q('#dockSequence span').title===original[0], 'sequence not discovery order');
        check(q('#dockBatch').getBoundingClientRect().bottom <= main.getBoundingClientRect().bottom, 'grouping visible');
        await click('#dockBatch');
        check(last().clients.length === 3 && STORE.state.profile.regionsEnabled,'batch create');
        check(last().clients.join()===original.join(), 'one click preset');
        check(last().fitClientAspect && last().width===516 && last().height===324, 'mixed 16:10 row height');
        check(q('#dockFitPreview').textContent.includes('256×107'), 'ultrawide game preview');
        const fittedOrigin = [last().x,last().y];
        await change('#regH',500);
        check(!last().fitClientAspect, 'custom height restores manual grid');
        await click('#btnMatchThumbReg');
        check(last().fitClientAspect && last().height===324 && Number(q('#regH').value)===324, 'fit to game not profile');
        check(fittedOrigin.join()===[last().x,last().y].join() && last().clients.join()===original.join(), 'fit preserves origin and order');
        await click('#undoLayout');
        check(last().height===500 && !last().fitClientAspect,'undo fit');
        await click('#undoLayout');
        const layout = (names,clients,hidden=[]) => dockFit({clients:names}, {thumbnailWidth:192,thumbnailHeight:200,disabledThumbnails:hidden}, clients, {width:2560,height:1440});
        const seven = Array.from({length:7},(_,i)=>({title:String(i),isEve:true,gameSize:{width:2560,height:1440}}));
        const sevenFit = layout(seven.map(c=>c.title),seven);
        check(sevenFit.width===584 && sevenFit.height===332,'seven games at 192x108 despite profile height');
        const subset = layout(['0','1','offline'],[...seven,{title:'other',isEve:true,gameSize:{width:900,height:900}}],['1']);
        check(subset.width===192 && subset.height===108, 'exclude other docks, hidden and offline');
        check(layout(['offline'],[]).height===200,'no measurement fallback');
        check(layout(['0'],[{...seven[0],gameSize:{width:0,height:0}}]).height===200,'ignore invalid dimensions');
        const dockId = last().id;
        await click('#dockBatch');
        check(last().id===dockId && docks().length===3,'reuse dock');
        await click('#undoLayout');
        await click('[data-dock-down="0"]');
        check(preset()[1]===original[0] && last().clients.join()===preset().join(), 'dock to cycle');
        await click('#undoLayout');
        check(preset().join()===original.join() && last().clients.join()===original.join(), 'undo both orders');
        await click('[data-dock-idx="1"] input');
        await click('.dock-member:not([draggable]) input');
        check(last().clients.join()===original.join(),'checkbox restores preset slot');
        await click('#undoLayout');
        await click('#undoLayout');
        setWorkspace('hotkeys');
        await click('[data-cl-down="0"]');
        check(last().clients[1]===original[0] && last().clients.join()===preset().join(),'cycle to dock');
        setWorkspace('regions');
        await click('#undoLayout');
        const dt = new DataTransfer();
        for (const [slot,type] of [[0,'dragstart'],[2,'dragover'],[2,'drop']]) {
          q(`[data-dock-idx="${slot}"]`).dispatchEvent(new DragEvent(type,{dataTransfer:dt,cancelable:true}));
        }
        await Promise.resolve();
        check(preset()[2]===original[0] && last().clients.join()===preset().join(),'drag row to slot');
        await click('#undoLayout');
        setWorkspace('fleet');
        for (const [slot,type] of [[2,'dragstart'],[0,'dragover'],[0,'drop']]) {
          q(`[data-roster-idx="${slot}"]`).dispatchEvent(new DragEvent(type,{dataTransfer:dt,cancelable:true}));
        }
        await Promise.resolve();
        check(last().clients[0]===original[2] && preset().join()===last().clients.join(),'roster to dock and preset');
        await click('#undoOrder');
        check(last().clients.join()===original.join(),'restore from roster');
        setWorkspace('regions');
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
        check(q('#dockSequence span').title===original[2], 'second group preview');
        await click('#dockBatch');
        check(last().clients.length===2, 'cycle group');
        check(last().sourceCycleId==='grp-2' && last().clients[0]===original[2],'named group order');
        await click('[data-dock-down="0"]');
        check(preset().join()===original.join() && STORE.state.profile.cycleGroups[1].clients[0]===original[0], 'overlapping preset isolation');
        await click('#undoLayout');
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
