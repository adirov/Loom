(() => {
    const { open } = window, { click } = HTMLElement.prototype, { dispatchEvent } = EventTarget.prototype, send = dispatchEvent.bind(window), Message = CustomEvent, Address = URL;
    const tell = address => { try { send(new Message(NAME, { detail: new Address(address, document.baseURI).href })); } catch {} };
    window.open = { open(address) { tell(address); return Reflect.apply(open, this, arguments); } }.open;
    HTMLElement.prototype.click = { click() { if (this.href) tell(this.href); return Reflect.apply(click, this, arguments); } }.click;
    EventTarget.prototype.dispatchEvent = { dispatchEvent(event) { if (event?.type === 'click' && this.href) tell(this.href); return Reflect.apply(dispatchEvent, this, arguments); } }.dispatchEvent;
})();
