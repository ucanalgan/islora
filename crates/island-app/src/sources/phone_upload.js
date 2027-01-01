const form = document.getElementById("upload");
const inputs = [...form.querySelectorAll("input")];
const button = form.querySelector(".main");
const list = document.getElementById("list");
const summary = document.getElementById("summary");
const labels = form.dataset;
const numbers = new Intl.NumberFormat(document.documentElement.lang, { maximumFractionDigits: 1 });
// Small pictures of a few photos only: each one costs the phone memory.
const MAX_THUMBS = 12;
let thumbs = 0;
const done = document.getElementById("done");
let items = [];
let busy = false;
let anySent = false;
let closing = 0;
let told = Promise.resolve();

// Tells the computer what comes next, so that it can close once all has come.
function tell(next) {
    told = told.then(() => fetch(next, { method: "POST" })).catch(() => {});
    clearTimeout(closing);
    if (next === "rest") {
        closing = setTimeout(close, Number(labels.restMs));
    }
    return told;
}

function close() {
    document.querySelector("h1").textContent = labels.closed;
    document.querySelectorAll("main > p").forEach((text) => text.remove());
    form.replaceWith(element("p", "", labels.closedHint));
}

function restIfAllCame() {
    if (!busy && anySent && waiting().length === 0) {
        tell("rest");
    }
}

function size(bytes) {
    const units = ["B", "KB", "MB", "GB"];
    let unit = 0;
    while (bytes >= 1024 && unit < units.length - 1) {
        bytes /= 1024;
        unit += 1;
    }
    return numbers.format(unit === 0 ? bytes : Math.max(bytes, 0.1)) + " " + units[unit];
}

function counted(count, one, many) {
    return count === 1 ? one : many.replace("#", count);
}

function element(tag, className, text) {
    const made = document.createElement(tag);
    made.className = className || "";
    made.textContent = text || "";
    return made;
}

function picture(file) {
    const dot = file.name.lastIndexOf(".");
    const kind = dot > 0 ? file.name.slice(dot + 1, dot + 5).toUpperCase() : "";
    const plain = element("div", "thumb", kind);
    plain.setAttribute("aria-hidden", "true");
    if (!file.type.startsWith("image/") || thumbs >= MAX_THUMBS) {
        return plain;
    }
    thumbs += 1;
    const image = element("img", "thumb");
    image.alt = "";
    const address = URL.createObjectURL(file);
    image.onload = () => URL.revokeObjectURL(address);
    image.onerror = () => {
        URL.revokeObjectURL(address);
        image.replaceWith(plain);
    };
    image.src = address;
    return image;
}

function add(file) {
    const row = element("li");
    const details = element("div");
    const status = element("span", "", size(file.size));
    const progress = element("progress");
    progress.max = 100;
    progress.value = 0;
    progress.setAttribute("aria-label", file.name);
    details.append(element("b", "", file.name), status, progress);
    const remove = element("button", "drop", "\u00d7");
    remove.type = "button";
    remove.setAttribute("aria-label", labels.remove + ": " + file.name);
    row.append(picture(file), details, remove);
    const item = { file, row, status, progress, state: "ready" };
    remove.addEventListener("click", () => {
        // A sent row has no button to go to.
        const open = items.filter((other) => other.state !== "done");
        const at = open.indexOf(item);
        const next = open[at + 1] || open[at - 1];
        items = items.filter((other) => other !== item);
        row.remove();
        (next ? next.row.querySelector(".drop") : inputs[0]).focus();
        summary.textContent = "";
        update();
        restIfAllCame();
    });
    if (file.size > Number(labels.maxBytes)) {
        show(item, "refused", labels.tooLarge);
    }
    items.push(item);
    list.append(row);
}

function show(item, state, text) {
    item.state = state;
    item.status.textContent = text;
    item.row.className = state === "refused" ? "failed" : state;
}

function waiting() {
    return items.filter((item) => item.state === "ready" || item.state === "failed");
}

function update() {
    const next = waiting();
    form.classList.toggle("busy", busy);
    inputs.forEach((input) => { input.disabled = busy; });
    button.disabled = busy || next.length === 0;
    done.hidden = busy || !anySent;
    if (busy) {
        return;
    }
    if (next.length === 0) {
        button.textContent = labels.send;
    } else if (next.every((item) => item.state === "failed")) {
        button.textContent = labels.retry;
    } else {
        const total = next.reduce((sum, item) => sum + item.file.size, 0);
        button.textContent = counted(next.length, labels.sendOne, labels.sendMany) + " \u00b7 " + size(total);
    }
}

// Asks first whether a large file fits, rather than after sending all of it.
const ASK_FROM = 64 * 1024 * 1024;

async function refusal(item) {
    if (item.file.size < ASK_FROM) {
        return null;
    }
    const answer = await fetch("upload", {
        method: "POST",
        headers: {
            "X-Islora-Filename": encodeURIComponent(item.file.name),
            "X-Islora-Size": String(item.file.size),
        },
    });
    return answer.ok ? null : { saved: false, message: await answer.text() };
}

function send(item) {
    return new Promise((resolve) => {
        const request = new XMLHttpRequest();
        request.open("POST", "upload");
        request.setRequestHeader("X-Islora-Filename", encodeURIComponent(item.file.name));
        request.upload.onprogress = (event) => {
            if (event.lengthComputable && event.total > 0) {
                const percent = Math.floor(event.loaded * 100 / event.total);
                item.progress.value = percent;
                item.status.textContent = labels.sending + " " + percent + "%";
            }
        };
        request.onload = () => resolve({ saved: request.status === 201, message: request.responseText });
        request.onerror = request.onabort = () => resolve({ saved: false, message: "" });
        request.send(item.file);
    });
}

inputs.forEach((input) => input.addEventListener("click", () => {
    if (anySent) {
        tell("more");
    }
}));

inputs.forEach((input) => input.addEventListener("cancel", restIfAllCame));

done.addEventListener("click", async () => {
    done.disabled = true;
    await tell("done");
    close();
});

inputs.forEach((input) => input.addEventListener("change", () => {
    // What was sent makes room for the new choice; the rest stays.
    items.filter((item) => item.state === "done").forEach((item) => item.row.remove());
    thumbs = list.querySelectorAll("img").length;
    items = items.filter((item) => item.state !== "done");
    [...input.files].forEach(add);
    input.value = "";
    summary.textContent = "";
    update();
}));

form.addEventListener("submit", async (event) => {
    event.preventDefault();
    const next = waiting();
    if (busy || next.length === 0) {
        return;
    }
    busy = true;
    summary.textContent = "";
    update();
    let sent = 0;
    for (const [index, item] of next.entries()) {
        button.textContent = labels.progress.replace("#", index + 1).replace("#", next.length);
        item.progress.value = 0;
        show(item, "sending", labels.sending);
        let result;
        try {
            result = await refusal(item) || await send(item);
        } catch {
            result = { saved: false, message: "" };
        }
        if (result.saved) {
            sent += 1;
            anySent = true;
            const renamed = result.message && result.message !== item.file.name;
            show(item, "done", renamed ? labels.savedAs + " " + result.message : labels.saved);
        } else {
            show(item, "failed", result.message || labels.failed);
        }
    }
    busy = false;
    const failed = next.length - sent;
    summary.textContent = [
        sent > 0 ? counted(sent, labels.sentOne, labels.sentMany) : "",
        failed > 0 ? counted(failed, labels.failedOne, labels.failedMany) : "",
    ].filter(Boolean).join(" \u00b7 ");
    update();
    restIfAllCame();
});
