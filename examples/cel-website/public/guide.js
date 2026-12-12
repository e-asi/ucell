"use strict";
(() => {
    const lessons = window.CelGuideLessons;
    const copy = {
        zh: {
            title: "Cel 趣学指南",
            intro: "共 {total} 课。前 11 课从一条到期判断写起，逐步完成能定时执行、失败重试和保存进度的任务服务。后续练习可以单独选学，从处理文本和查表，到编写泛型算法、解码二进制帧和收取 Actor 回复。",
            start: "开始第一课", resume: "继续第 {n} 课", catalog: "课程目录", lesson: "第 {n} 课", stages: ["到期规则", "Actor 与调度", "从项目到交付", "实用语言基础", "进阶语言与消息"],
            practice: "动手练习", expected: "查看预期结果", open: "在编辑器中打开", download: "下载源码",
            local: "在本地运行", project: "下载完整课程项目 (.zip)", prev: "上一课", next: "下一课",
            picker: "选择课程", source: "练习源码", terminal: "本地命令",
            unknown: "找不到这节课", return: "返回课程目录"
        },
        en: {
            title: "The Cel learning guide",
            intro: "Choose from {total} lessons. The first eleven build a task service that schedules work, retries failures and restores saved tasks. The remaining exercises stand alone and cover text, lookups, generic algorithms, binary frames and actor replies.",
            start: "Start the first lesson", resume: "Continue lesson {n}", catalog: "Course contents", lesson: "Lesson {n}", stages: ["Deadline rules", "Actors and scheduling", "From project to package", "Practical language basics", "Advanced language and messaging"],
            practice: "Try it yourself", expected: "Show expected result", open: "Open in editor", download: "Download source",
            local: "Run locally", project: "Download the complete project (.zip)", prev: "Previous lesson", next: "Next lesson",
            picker: "Choose a lesson", source: "Exercise source", terminal: "Local commands",
            unknown: "Lesson not found", return: "Back to the course"
        }
    };
    const stages = [[0, 3], [3, 7], [7, 11], [11, 16], [16, lessons.length]];
    const lastLessonKey = "cel.website.guide.last";
    const number = (i) => String(i + 1).padStart(2, "0");
    const href = (lang, index) => "#/" + lang + "/learn" + (index === undefined ? "" : "/" + number(index));
    function element(tag, className, content) {
        const node = document.createElement(tag);
        if (className)
            node.className = className;
        if (content !== undefined)
            node.textContent = content;
        return node;
    }
    function link(target, label, className) {
        const node = element("a", className, label);
        node.href = target;
        return node;
    }
    function catalog(page, lang, t) {
        const head = element("header", "guide-heading");
        let last = -1;
        try {
            const file = localStorage.getItem(lastLessonKey);
            last = lessons.findIndex(lesson => lesson.file === file);
        }
        catch { }
        head.append(element("h1", "", t.title), element("p", "", t.intro.replace("{total}", String(lessons.length))), link(href(lang, Math.max(0, last)), (last < 0 ? t.start : t.resume.replace("{n}", number(last))) + " →", "site-btn primary"));
        const groups = element("div", "guide-groups");
        stages.forEach(([start, end], s) => {
            const section = element("section", "guide-group");
            section.append(element("h2", "", t.stages[s]));
            const list = element("ol", "guide-list");
            list.start = start + 1;
            lessons.slice(start, end).forEach((lesson, offset) => {
                const index = start + offset;
                const row = element("li");
                const item = link(href(lang, index), "", "guide-row");
                const summary = element("span", "guide-row-text");
                summary.append(element("strong", "", lesson.title[lang]), element("span", "", lesson.intro[lang]));
                const arrow = element("span", "guide-arrow", "→");
                arrow.setAttribute("aria-hidden", "true");
                item.append(element("span", "guide-number", number(index)), summary, arrow);
                row.append(item);
                list.append(row);
            });
            section.append(list);
            groups.append(section);
        });
        page.append(head, groups);
    }
    function tableOfContents(lang, index, t) {
        const nav = element("nav", "guide-side");
        nav.setAttribute("aria-label", t.catalog);
        nav.append(link(href(lang), t.catalog, "guide-side-title"));
        const list = element("ol");
        lessons.forEach((lesson, i) => {
            const li = element("li");
            const a = link(href(lang, i), "");
            a.append(element("span", "guide-index", number(i)), document.createTextNode(lesson.title[lang]));
            if (index === i)
                a.setAttribute("aria-current", "page");
            li.append(a);
            list.append(li);
        });
        const label = element("label", "guide-select-label");
        label.append(element("span", "", t.picker));
        const select = element("select");
        lessons.forEach((lesson, i) => {
            const option = element("option", "", number(i) + " · " + lesson.title[lang]);
            option.value = href(lang, i);
            option.selected = i === index;
            select.append(option);
        });
        select.addEventListener("change", () => { location.hash = select.value; });
        label.append(select);
        nav.append(list, label);
        return nav;
    }
    function sourceDownload(source, file, t) {
        const button = element("button", "guide-download", t.download);
        button.type = "button";
        button.addEventListener("click", () => {
            const url = URL.createObjectURL(new Blob([source + "\n"], { type: "text/plain;charset=utf-8" }));
            const anchor = link(url, "");
            anchor.download = file;
            anchor.click();
            setTimeout(() => URL.revokeObjectURL(url), 1000);
        });
        return button;
    }
    function codeSample(lesson, index, t) {
        const box = element("div", "guide-sample code-card");
        const bar = element("div", "code-top");
        const name = element("span", "", lesson.file);
        const button = element("button", "code-edit", t.open);
        button.type = "button";
        button.setAttribute("aria-controls", "ce-drawer");
        button.addEventListener("click", () => {
            const titles = {
                zh: copy.zh.lesson.replace("{n}", number(index)) + " · " + lesson.title.zh,
                en: copy.en.lesson.replace("{n}", number(index)) + " · " + lesson.title.en
            };
            window.CelEditor.open(lesson.source, {
                id: "guide-" + lesson.file, titles, filename: lesson.file, mode: "program", previousDefault: lesson.previousDefault
            });
        });
        bar.append(name, button);
        const pre = element("pre", "site-code");
        pre.tabIndex = 0;
        pre.setAttribute("aria-label", t.source);
        const code = element("code", "", lesson.source);
        if (window.CelCode)
            code.innerHTML = window.CelCode(lesson.source);
        pre.append(code);
        box.append(bar, pre);
        return box;
    }
    function pager(lang, index, t) {
        const nav = element("nav", "guide-pager");
        nav.setAttribute("aria-label", t.picker);
        const previous = index > 0 ? index - 1 : undefined;
        const next = index < lessons.length - 1 ? index + 1 : undefined;
        const neighbors = [[t.prev, previous], [t.next, next]];
        for (const [direction, target] of neighbors) {
            const a = link(href(lang, target), "");
            const label = element("span", "", target === undefined ? t.catalog : direction);
            const arrow = element("span", "guide-pager-arrow", direction === t.prev ? "← " : " →");
            arrow.setAttribute("aria-hidden", "true");
            if (direction === t.prev)
                label.prepend(arrow);
            else
                label.append(arrow);
            a.append(label, element("strong", "", target === undefined ? t.return : lessons[target].title[lang]));
            nav.append(a);
        }
        return nav;
    }
    function chapter(page, lang, index, t) {
        const lesson = lessons[index];
        try {
            localStorage.setItem(lastLessonKey, lesson.file);
        }
        catch { }
        const columns = element("div", "guide-chapter");
        const article = element("article", "guide-article");
        const crumb = element("div", "guide-crumb");
        crumb.append(link(href(lang), t.title), document.createTextNode(" / " + t.lesson.replace("{n}", number(index))));
        article.append(crumb, element("h1", "", lesson.title[lang]), element("p", "guide-intro", lesson.intro[lang]), element("p", "guide-prose", lesson.body[lang]));
        const practice = element("section", "guide-practice");
        practice.append(element("h2", "", t.practice), element("p", "guide-prose", lesson.exercise[lang]), codeSample(lesson, index, t));
        const results = element("details", "guide-expected");
        results.append(element("summary", "", t.expected), element("p", "guide-prose", lesson.expected[lang]));
        practice.append(results);
        const local = element("section", "guide-local");
        const title = element("div", "guide-local-title");
        title.append(element("h2", "", t.local), sourceDownload(lesson.source, lesson.file, t));
        local.append(title, element("p", "guide-prose", lesson.local[lang]));
        if (lesson.projectArchive) {
            const archive = link("guide-project.zip", t.project, "guide-project");
            archive.download = "guide-project.zip";
            local.append(archive);
        }
        const commands = element("pre", "guide-commands");
        commands.tabIndex = 0;
        commands.setAttribute("aria-label", t.terminal);
        commands.append(element("code", "", lesson.commands));
        local.append(commands);
        article.append(practice);
        window.CelGuideWorkshop?.(lang, lesson.file, article);
        article.append(local, pager(lang, index, t));
        columns.append(tableOfContents(lang, index, t), article);
        page.append(columns);
    }
    window.CelGuide = {
        render({ lang, path, root }) {
            const t = copy[lang];
            const page = element("div", "site-wrap guide-page");
            if (path === "learn") {
                catalog(page, lang, t);
            }
            else {
                const id = path.split("/")[1];
                const index = lessons.findIndex((_, i) => number(i) === id && path === "learn/" + id);
                if (index < 0)
                    page.append(element("h1", "", t.unknown), link(href(lang), t.return, "text-link"));
                else
                    chapter(page, lang, index, t);
            }
            root.replaceChildren(page);
        }
    };
})();
