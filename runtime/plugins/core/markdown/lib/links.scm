;;; core:markdown — links.scm. See docs/links.md.

(define md-links/url-pattern (regex "^[a-z][a-z0-9+.-]*://[^\\s]+$"))
(define md-links/scheme-pattern (regex "^[a-z][a-z0-9+.-]{1,31}$"))
(define md-links/opened-schemes '("http" "https" "mailto"))
(define md-links/image-pattern (regex "\\.(png|jpe?g|gif|webp|svg|bmp|ico|avif|tiff?)$"))

(define (md-links/matches? text pattern)
  (pair? (string-matches text pattern)))

;;; See docs/links.md's "Link paste".
(define (md-links/paste-link pane pasted previous)
  (and previous
       (not (string-contains previous "\n"))
       (not (string-contains previous "["))
       (not (string-contains previous "]"))
       (not (string-suffix? "\\" previous))
       (not (md-links/matches? previous md-links/url-pattern))
       (let ([destination (md-links/destination pane pasted)])
         (and destination (string-append "[" previous "](" destination ")")))))

(define (md-links/destination pane pasted)
  (let ([destination (md-destinations/encode pasted)])
    (and destination
         (or (md-links/matches? pasted md-links/url-pattern)
             (and (not (string-prefix? "#" pasted))
                  (let ([path (md-destinations/resolve pane (car (md-destinations/split pasted)))])
                    (and path (file-exists? path)))))
         destination)))

(define md-links/inline-query
  (string-append
    "(inline_link (link_destination) @destination) @inline\n"
    "(image (link_destination) @destination) @image\n"
    "(uri_autolink) @url\n"
    "(email_autolink) @email\n"
    "[(full_reference_link) (collapsed_reference_link) (shortcut_link)] @reference\n"))

(define md-links/heading-query
  (string-append
    "(atx_heading (inline) @text) @atx\n"
    "(setext_heading (paragraph (inline) @text)) @setext\n"))

(define md-links/slug-chars (regex "[\\p{L}\\p{N}_ -]+"))

(define-record-type <md-links/wait>
  (md-links/wait pane fragment generation timer)
  md-links/wait?
  (pane md-links/wait-pane)
  (fragment md-links/wait-fragment)
  (generation md-links/wait-generation)
  (timer md-links/wait-timer))

;;; The follow waiting for its buffer's tree, or `#f`. See docs/links.md's "Following links".
(define md-links/*waiting* (box #f))
(define md-links/parse-wait-ms 1000)

(define (md-links/text pane capture)
  (buffer-text pane #:range (hash 'start-char (md-preview/capture-start capture)
                                  'end-char (md-preview/capture-end capture))))

;;; The inline conceals drawn on the lines `captures` lie on, in drawing order.
(define (md-links/conceals target captures)
  (let* ([reader (md-preview/line-reader target)]
         [line-of (md-preview/lines-line-of reader)]
         [line-info (md-preview/lines-info reader)])
    (md-preview/drawn line-of line-info
      (md-preview/inline-elements
        (md-preview/captures target "markdown.inline" md-preview/inline-query
                             (map (lambda (c) (md-preview/line-span line-of c)) captures))
        line-of line-info (lambda (start) #f)))))

;;; `text`, the buffer's text from offset `start`, as the preview shows it once `conceals` apply.
(define (md-links/shown-text text start conceals)
  (md-preview/shown-text (cons start (+ start (string-length text))) conceals
                         (md-preview/line-slicer (cons start text))))

;;; The match of the innermost link holding `head`, or `#f`: its kind first, the text it targets last.
(define (md-links/link-at pane head)
  (let ([line (char-offset->line pane head)])
    (md-preview/innermost
      (map (lambda (found)
             (if (equal? (car (car found)) "reference") (list (md-links/bracketed pane (car found))) found))
           (md-preview/captures pane "markdown.inline" md-links/inline-query
                                (list (hash 'start-line line 'end-line (+ line 1)))))
      head
      (+ head 1)
      car)))

;;; `capture` widened over one more pair of brackets around it. See docs/links.md's "Following links".
(define (md-links/bracketed pane capture)
  (let ([start (md-preview/capture-start capture)]
        [end (md-preview/capture-end capture)])
    (if (and (> start 0)
             (let ([text (buffer-text pane #:range (hash 'start-char (- start 1) 'end-char (+ end 1)))])
               (and (string-prefix? "[[" text) (string-suffix? "]]" text))))
        (list (car capture) (- start 1) (+ end 1))
        capture)))

;;; What the link `match` targets, as shown, an angle destination's `<` `>` dropped.
(define (md-links/target pane match)
  (let* ([capture (last match)]
         [text (md-links/shown-text (md-links/text pane capture) (md-preview/capture-start capture)
                                    (md-links/conceals pane (list capture)))])
    (if (and (string-prefix? "<" text) (string-suffix? ">" text))
        (substring text 1 (- (string-length text) 1))
        text)))

(define (md-links/ask-server! pane)
  (and (command-exists? "lsp/goto-definition")
       (begin (call! "lsp/goto-definition" pane) #t)))

;;; `target`'s scheme, lowercased, or `#f`. See docs/links.md's "Following links".
(define (md-links/scheme target)
  (let* ([at (string-contains target ":")]
         [scheme (and at (substring target 0 at))])
    (and scheme
         (md-links/matches? scheme md-links/scheme-pattern)
         (string-downcase scheme))))

;;; Opens a URL or an image's path in the system's app. See docs/links.md's "Following links".
(define (md-links/open-externally! target)
  (let ([scheme (md-links/scheme target)])
    (cond
      [(and scheme (not (member scheme md-links/opened-schemes)))
       (error (string-append "markdown: g d opens only http, https and mailto links, not " scheme ":"))]
      [(not (or scheme (md-links/matches? target md-links/image-pattern)))
       (error (string-append "markdown: g d opens only an image's file in the system's app, not " target))]))
  (let ([command (case (platform-os)
                   [(macos) (list "open" target)]
                   [(windows) (list "rundll32" "url.dll,FileProtocolHandler" target)]
                   [else (list "xdg-open" target)])])
    (spawn-async!
      (car command)
      (cdr command)
      (lambda (result)
        (unless (equal? (hashmap-ref result 'exit) 0)
          (log! 'warning (string-append "markdown: could not open " target ": "
                                        (string-trim-both (hashmap-ref result 'stderr))))))))
  #t)

(define (md-links/slug text)
  (let ([lower (string-downcase text)])
    (string-map
      (lambda (c) (if (char=? c #\space) #\- c))
      (apply string-append (map (lambda (span) (substring lower (car span) (cdr span)))
                                (string-matches lower md-links/slug-chars))))))

;;; A heading's shown text, an ATX heading's closing `#`s dropped, given its own `conceals`.
(define (md-links/heading-text target match conceals)
  (let* ([capture (cadr match)]
         [raw (md-links/text target capture)]
         [closing (and (equal? (car (car match)) "atx") (md-headings/closing-cols raw 0))]
         [kept (if closing (substring raw 0 (car closing)) raw)])
    (string-trim-both (md-links/shown-text kept (md-preview/capture-start capture) conceals))))

;;; Each heading of `target` in order, as `(name . start)`. See docs/links.md's "Following links".
(define (md-links/named-headings target)
  (let* ([matches (syntax-captures target "markdown" md-links/heading-query)]
         [texts (map cadr matches)]
         [owned (md-preview/bucket (map md-preview/extent texts)
                                   (md-links/conceals target texts)
                                   md-preview/conceal-start)]
         [counts (box (hash))])
    (map (lambda (match conceals)
           (let* ([slug (md-links/slug (md-links/heading-text target match conceals))]
                  [n (or (hashmap-ref/default (unbox counts) slug #f) 0)])
             (md-preview/box-insert! counts slug (+ n 1))
             (cons (if (= n 0) slug (string-append slug "-" (number->string n)))
                   (md-preview/capture-start (car match)))))
         matches
         owned)))

;;; See docs/links.md's "Following links".
(define (md-links/heading-at target fragment)
  (let ([wanted (string-downcase fragment)])
    (and (language-has-grammar? "markdown")
         (md-preview/markdown-buffer? target)
         (let ([named (assoc wanted (md-links/named-headings target))])
           (and named (cdr named))))))

(define (md-links/warn-missed fragment)
  (log! 'warning (string-append "markdown: no heading #" fragment)))

(define (md-links/goto! pane target offset)
  (goto-location! pane (hash 'target target 'char-offset offset)))

(define (md-links/stop-waiting!)
  (let ([waiting (unbox md-links/*waiting*)])
    (when waiting
      (let ([timer (md-links/wait-timer waiting)])
        (when timer (cancel-timer! timer)))
      (set-box! md-links/*waiting* #f))))

(define (md-links/warn-waiting!)
  (let ([waiting (unbox md-links/*waiting*)])
    (md-links/warn-missed (md-links/wait-fragment waiting))
    (set-box! md-links/*waiting*
              (md-links/wait (md-links/wait-pane waiting) (md-links/wait-fragment waiting)
                             (md-links/wait-generation waiting) #f))))

;;; Whether a parse of `target` may still bring the heading. See docs/links.md's "Following links".
(define (md-links/may-parse? target)
  (let ([entry (md-preview/entry target)])
    (and (language-has-grammar? "markdown")
         (member (get-buffer-option target 'language) '("markdown" ""))
         (not (and entry (equal? (md-preview/buffer-state-generation entry) (buffer-generation target)))))))

;;; Shows `target` at the heading `encoded` names, or at its start. See docs/links.md's "Following links".
(define (md-links/show! pane target encoded)
  (let* ([fragment (and encoded (not (equal? encoded "")) (md-destinations/decode encoded))]
         [offset (and fragment (md-links/heading-at target fragment))])
    (cond
      [offset (md-links/goto! pane target offset)]
      [(and fragment (md-links/may-parse? target))
       (let ([shown (md-links/goto! pane target 0)])
         (set-box! md-links/*waiting*
                   (md-links/wait shown fragment (buffer-generation shown)
                                   (after! md-links/parse-wait-ms md-links/warn-waiting!))))]
      [else
       (when fragment (md-links/warn-missed fragment))
       (md-links/goto! pane target 0)])
    #t))

(define (md-links/follow-waiting! buffer)
  (let ([waiting (unbox md-links/*waiting*)])
    (when (and waiting (equal? (buffer-key (md-links/wait-pane waiting)) (buffer-key buffer)))
      (md-links/stop-waiting!)
      (let ([pane (md-links/wait-pane waiting)]
            [fragment (md-links/wait-fragment waiting)])
        (when (and (pane-live? pane)
                   (equal? (buffer-generation pane) (md-links/wait-generation waiting))
                   (= 0 (call! "stdlib/cursor-char-offset" (buffer-selections pane))))
          (let ([offset (md-links/heading-at pane fragment)])
            (cond
              [offset (md-links/goto! pane pane offset)]
              [(md-links/wait-timer waiting) (md-links/warn-missed fragment)])))))))

(define (md-links/follow-target! pane target image?)
  (let ([parts (md-destinations/split target)])
    (cond
      [(md-links/scheme target) (md-links/open-externally! target)]
      [(string-prefix? "#" target) (md-links/show! pane pane (cdr parts))]
      [else
       (let ([path (md-destinations/resolve pane (md-destinations/decode (car parts)))])
         (cond
           [(not path) (error (string-append "markdown: a buffer with no file can't follow " target))]
           [(not (file-exists? path)) (error (string-append "markdown: no file " path))]
           [(dir? path) (error (string-append "markdown: " path " is a folder"))]
           [(and image? (md-links/matches? path md-links/image-pattern)) (md-links/open-externally! path)]
           [else (md-links/show! pane (open-buffer! path) (cdr parts))]))])))

;;; See docs/links.md's "Following links".
(define (md-links/follow! pane)
  (md-links/stop-waiting!)
  (let ([match (md-links/link-at pane (call! "stdlib/cursor-char-offset" (buffer-selections pane)))])
    (and match
         (let ([kind (car (car match))])
           (cond
             [(equal? kind "reference") (md-links/ask-server! pane)]
             [(equal? kind "email")
              (md-links/open-externally! (string-append "mailto:" (md-links/target pane match)))]
             [else (md-links/follow-target! pane (md-links/target pane match) (equal? kind "image"))])))))
