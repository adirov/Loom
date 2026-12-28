(() => {
    const { get: action } = Object.getOwnPropertyDescriptor(HTMLFormElement.prototype, 'action');
    const tell = address => { if (typeof address === 'string') window.webkit.messageHandlers[NAME].postMessage(address); };
    if (window.navigation) window.navigation.addEventListener('navigate', event => { if (!event.destination.sameDocument) tell(event.destination.url); });
    else window.addEventListener('click', event => { if (event.isTrusted) tell(''); }, true);
    for (const kind of ['click', 'auxclick']) window.addEventListener(kind, event => {
        const address = event.composedPath().find(part => part.href)?.href;
        tell(address?.baseVal ?? address);
    }, true);
    for (const kind of ['submit', 'formdata']) window.addEventListener(kind, event => tell(event.submitter?.formAction ?? action.call(event.target)), true);
    window.addEventListener(NAME, event => tell(event.detail), true);
})();
