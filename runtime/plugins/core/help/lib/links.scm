;;; core:help — lib/links.scm: a page's headings, a link's target, and the place it names. See README.md's "Links".

(define help/link-pattern (regex "\\[[^\\]]*\\]\\([^)]*\\)|<[a-z]+:[^>]*>"))

;;; `line` with each code span's text blanked, its length kept, so a link
;;; written inside one is not found.
(define (help/without-code line)
  (let loop ([chars (string->list line)] [out '()] [code? #f])
    (cond
      [(null? chars) (list->string (reverse out))]
      [(char=? (car chars) #\`) (loop (cdr chars) (cons #\` out) (not code?))]
      [code? (loop (cdr chars) (cons #\space out) #t)]
      [else (loop (cdr chars) (cons (car chars) out) #f)])))

;;; The target of the link `line` holds at char column `col`, or `#f`.
(define (help/link-at line col)
  (let ([span (find (lambda (span) (and (<= (car span) col) (< col (cdr span))))
                    (string-matches (help/without-code line) help/link-pattern))])
    (and span
         (let ([link (substring line (car span) (cdr span))])
           (if (string-prefix? "<" link)
               (substring link 1 (- (string-length link) 1))
               (let ([open (string-contains link "](")])
                 (substring link (+ open 2) (- (string-length link) 1))))))))

(define (help/external? target)
  (or (string-prefix? "http://" target)
      (string-prefix? "https://" target)
      (string-prefix? "mailto:" target)))

;;; `relative`, read from the folder of `page`, as a page path: "." and ".."
;;; parts resolved.
(define (help/join-page page relative)
  (let loop ([parts (string-split relative "/")]
             [folder (reverse (cdr (reverse (string-split page "/"))))])
    (cond
      [(null? parts) (string-join folder "/")]
      [(member (car parts) '("" ".")) (loop (cdr parts) folder)]
      [(equal? (car parts) "..")
       (when (null? folder)
         (error (string-append "help: the link " relative " leaves the manual")))
       (loop (cdr parts) (reverse (cdr (reverse folder))))]
      [else (loop (cdr parts) (append folder (list (car parts))))])))

(define help/slug-specials
  (string->list " \t~`!@#$%^&*()-_+=[]{}|\\;:\"'\x201C;\x201D;\x2018;\x2019;<>,.?/"))

;;; `text` with each link reduced to the text it shows.
(define (help/link-text text)
  (let loop ([s text])
    (let* ([middle (string-contains s "](")]
           [close (and middle (help/index-from s #\) middle))])
      (if close
          (loop (string-append (substring s 0 middle) (string-drop s (+ close 1))))
          s))))

;;; The anchor the website gives a heading reading `text`: lowercase, each
;;; run of spaces and punctuation one `-`, none at either end.
(define (help/slug text)
  (let loop ([chars (string->list (string-downcase (help/link-text text)))] [out '()] [dash? #f])
    (cond
      [(null? chars)
       (let ([slug (list->string (reverse out))])
         (if (and (positive? (string-length slug)) (char-numeric? (string-ref slug 0)))
             (string-append "_" slug)
             slug))]
      [(memv (car chars) help/slug-specials) (loop (cdr chars) out (pair? out))]
      [dash? (loop (cdr chars) (cons (car chars) (cons #\- out)) #f)]
      [else (loop (cdr chars) (cons (car chars) out) #f)])))

;;; The text of the `#` heading `line`, or `#f`.
(define (help/heading-text line)
  (let ([hashes (or (help/index-from line #\space 0) 0)])
    (and (<= 1 hashes 6)
         (string-every (lambda (c) (char=? c #\#)) (substring line 0 hashes))
         (string-trim-both (string-drop line (+ hashes 1))))))

;;; The `(line . text)` headings of `lines`, those in a code block and the
;;; block markers left out, since a table row names no anchor on the
;;; manual's website.
(define (help/headings lines)
  (let loop ([rest lines] [at 0] [fence? #f] [headings '()])
    (if (null? rest)
        (reverse headings)
        (let* ([line (car rest)]
               [text (and (not fence?) (not (help/marker-term line)) (help/heading-text line))])
          (cond
            [(help/fence? line) (loop (cdr rest) (+ at 1) (not fence?) headings)]
            [text (loop (cdr rest) (+ at 1) fence? (cons (cons at text) headings))]
            [else (loop (cdr rest) (+ at 1) fence? headings)])))))

(define help/*anchors* (box (hashmap (make-default-comparator))))

;;; `page`'s anchors, each to the 0-based line of its heading, a repeated
;;; heading's anchor numbered `-1`, `-2` and so on. Read once a session.
(define (help/anchors page)
  (or (hashmap-ref/default (unbox help/*anchors*) page #f)
      (let loop ([rest (help/headings (help/page-lines page))]
                 [seen (hashmap (make-default-comparator))]
                 [anchors (hashmap (make-default-comparator))])
        (if (null? rest)
            (begin (set-box! help/*anchors* (hashmap-set (unbox help/*anchors*) page anchors))
                   anchors)
            (let* ([slug (help/slug (cdar rest))]
                   [count (hashmap-ref/default seen slug 0)]
                   [anchor (if (zero? count) slug (string-append slug "-" (number->string count)))])
              (loop (cdr rest)
                    (hashmap-set seen slug (+ count 1))
                    (hashmap-set anchors anchor (caar rest))))))))

;;; The `(page . line)` place the link `target` names from `page`.
(define (help/link-place page target)
  (let* ([hash-at (string-contains target "#")]
         [path (if hash-at (substring target 0 hash-at) target)]
         [anchor (and hash-at (string-drop target (+ hash-at 1)))]
         [linked (if (string-null? path) page (help/join-page page path))])
    (unless (file? (help/page-path linked))
      (error (string-append "help: the link " target " names no page of the manual")))
    (cons linked
          (if (and anchor (not (string-null? anchor)))
              (or (hashmap-ref/default (help/anchors linked) anchor #f)
                  (begin
                    (log! 'warning (string-append "help: " linked " has no heading #" anchor))
                    0))
              0))))
