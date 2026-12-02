// Only fixture data and host wiring live here; navigation and scrolling run the unchanged app code.
window.previewChats = new Map();
(() => {
  const labels = {
    'chat.rail_position': 'Messaggio {current} di {total}',
    'chat.rail_range': 'Messaggi {from}\u2013{to} di {total}',
    'chat.rail_image': 'Immagine',
    'chat.rail_attachment': 'Allegato',
  };
  document.querySelectorAll('.workspace > .chat').forEach((chat, index) => {
    const box = chat.querySelector(':scope > .messages');
    box.tabIndex = -1;
    box.setAttribute('aria-label', 'Messaggi della chat');
    const nav = document.createElement('nav');
    nav.className = 'chat-rail';
    nav.hidden = true;
    nav.setAttribute('aria-label', 'Navigazione messaggi');
    nav.innerHTML = `<div class="chat-rail__track"></div>
      <div class="chat-rail__card" aria-hidden="true"><div class="chat-rail__body"><div class="chat-rail__inner"><p class="chat-rail__text"></p><p class="chat-rail__meta"><span class="chat-rail__when"></span><span class="chat-rail__place"></span></p><div class="chat-rail__thumbs" hidden></div></div></div></div>`;
    box.after(nav);
    const latest = document.createElement('button');
    latest.className = 'chip preview-latest';
    latest.textContent = 'Ultimi messaggi';
    latest.hidden = true;
    nav.after(latest);
    const state = { activeConversationId: `preview-${index}`, messages: [] };
    const collect = () => {
      state.messages = [...box.children].map((node, at) => {
        const user = node.classList.contains('umsg');
        node.classList.toggle('msg--user', user);
        node.dataset.messageIndex = String(at);
        return {
          role: user ? 'user' : 'assistant',
          content: (user ? node.querySelector('.umsg__text') : node)?.textContent || '',
          created_at: node.dataset.createdAt ? Date.parse(node.dataset.createdAt) : null,
          attachments: node.dataset.attachments ? JSON.parse(node.dataset.attachments) : [],
        };
      });
    };
    collect();
    const elements = { '#messages': box, '#chat-rail': nav, '#chat-latest': latest };
    const runtime = createPreviewChatRuntime({
      $: selector => {
        if (!elements[selector]) throw new Error(`Unknown fixture element: ${selector}`);
        return elements[selector];
      },
      state,
      messagePreview: message => message.content,
      t: key => {
        if (!(key in labels)) throw new Error(`Missing fixture translation: ${key}`);
        return labels[key];
      },
      isImageAttachment: file => typeof file?.data === 'string' &&
        ['image/png', 'image/jpeg', 'image/gif', 'image/webp'].includes(file.mime_type),
      isVideoAttachment: file => !!file?.video && typeof file.video.id === 'string' &&
        /^[a-f0-9]{64}$/.test(file.video.id),
      imageURL: file => file.video
        ? `data:image/jpeg;base64,${file.video.poster}`
        : `data:${file.mime_type};base64,${file.data}`,
    });
    const layout = () => {
      latest.style.top = `${box.offsetTop + box.offsetHeight - 40}px`;
      runtime.rail.schedule();
    };
    new ResizeObserver(layout).observe(box);
    const refresh = (saved = runtime.scroll.snapshot()) => {
      collect();
      runtime.rail.refresh();
      runtime.scroll.afterRender(saved);
      layout();
    };
    refresh({ following: true, top: 0 });
    previewChats.set(chat, { box, nav, state, ...runtime, refresh });
  });
  // The host is a scrolling presentation, unlike the app's fixed window.
  addEventListener('scroll', () => previewChats.forEach(({ rail }) => rail.schedule()), { passive: true });
})();
