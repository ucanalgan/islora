const form = document.getElementById("upload");
const inputs = [...form.querySelectorAll("input")];
const button = form.querySelector("button");
const results = document.getElementById("results");
const labels = form.dataset;
let retry = [];

function send(file, status) {
    return new Promise((resolve) => {
        const request = new XMLHttpRequest();
        request.open("POST", "upload");
        request.setRequestHeader("X-Islora-Filename", encodeURIComponent(file.name));
        request.upload.onprogress = (event) => {
            if (event.lengthComputable && event.total > 0) {
                status.textContent = labels.sending + " " + Math.floor(event.loaded * 100 / event.total) + "%";
            }
        };
        request.onload = () => resolve({ saved: request.status === 201, message: request.responseText });
        request.onerror = request.onabort = () => resolve({ saved: false, message: "" });
        request.send(file);
    });
}

function updateButton() {
    const picked = inputs.some((input) => input.files.length > 0);
    button.disabled = !picked && retry.length === 0;
    button.textContent = picked || retry.length === 0 ? labels.send : labels.retry;
}

inputs.forEach((input) => input.addEventListener("change", updateButton));
form.addEventListener("submit", async (event) => {
    event.preventDefault();
    const files = [...retry, ...inputs.flatMap((input) => [...input.files])];
    retry = [];
    button.disabled = true;
    inputs.forEach((input) => {
        input.disabled = true;
        input.value = "";
    });
    results.replaceChildren();
    try {
        for (const file of files) {
            const row = document.createElement("li");
            const details = document.createElement("div");
            const name = document.createElement("b");
            const status = document.createElement("span");
            name.textContent = file.name;
            details.append(name, status);
            row.append(details);
            results.append(row);
            if (file.size > Number(labels.maxBytes)) {
                status.textContent = labels.tooLarge;
                continue;
            }
            status.textContent = labels.sending;
            let result;
            try {
                result = await send(file, status);
            } catch {
                result = { saved: false, message: "" };
            }
            if (result.saved) {
                status.textContent = labels.saved + " " + result.message;
            } else {
                status.textContent = result.message || labels.failed;
                retry.push(file);
            }
        }
    } finally {
        inputs.forEach((input) => { input.disabled = false; });
        updateButton();
    }
});
