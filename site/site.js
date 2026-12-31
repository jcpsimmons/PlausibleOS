const $ = selector => document.querySelector(selector);
const main = $('main');
// The sections share a document. Report only known routes, never raw fragments.
window.va = window.va || function (...args) {
  (window.vaq = window.vaq || []).push(args);
};
let previousRoute;
function navigate() {
  const id = location.hash.slice(1);
  const sections = [...document.querySelectorAll('section')];
  const current = sections.find(s => s.id === id) || sections[0];
  const path = current.id === 'main' ? '/' : '/' + current.id;
  if (path !== previousRoute) {
    window.va('pageview', { route: path, path });
    previousRoute = path;
  }
  sections.forEach(s => s.hidden = s !== current);
  $('#caption').textContent = current.id === 'main' ? 'PlausibleOS' : current.querySelector('h2').textContent;
  for (const a of document.querySelectorAll('aside a')) {
    if (a.hash === '#' + current.id) a.setAttribute('aria-current','page');
    else a.removeAttribute('aria-current');
  }
  $('#status').textContent = 'Ready';
  window.scrollTo(0,0);
}
addEventListener('hashchange',navigate);
navigate();
$('#home').onclick = () => location.hash = 'main';
$('#min').onclick = () => { main.hidden = true; $('#restore').hidden = false; $('#restore').focus(); };
$('#restore').onclick = () => { main.hidden = false; $('#restore').hidden = true; $('#min').focus(); };
$('#max').onclick = e => {
  const full = main.classList.toggle('full');
  e.target.textContent = full ? '◆' : '▲';
  e.target.title = full ? 'Restore' : 'Maximize';
  e.target.setAttribute('aria-label',e.target.title);
};
for (const button of document.querySelectorAll('.copy')) {
  button.onclick = async () => {
    try {
      await navigator.clipboard.writeText(button.previousElementSibling.textContent);
      $('#status').textContent = 'Copied';
    } catch { $('#status').textContent = 'Select the command and copy it.'; }
  };
}
// docs/bounties.json, copied by build-site.sh. The buttons work without it.
fetch('bounties.json').then(r => r.ok ? r.json() : Promise.reject()).then(board => {
  const list = $('#bounties');
  const url = 'https://github.com/jcpsimmons/PlausibleOS/blob/master/docs/BOUNTIES.md#';
  for (const b of board.bounties.filter(b => b.first).slice(0,8)) {
    const a = document.createElement('a');
    a.href = url + b.id.toLowerCase();
    a.textContent = b.title;
    const li = document.createElement('li');
    li.append(a);
    list.append(li);
  }
  list.hidden = !list.children.length;
}).catch(() => {});
