;;; core:markdown — destinations.scm. See docs/links.md.

;;; See docs/links.md's "Destinations".
(define (md-destinations/split destination)
  (let ([at (string-contains destination "#")])
    (if at
        (cons (substring destination 0 at)
              (string-drop destination (+ at 1)))
        (cons destination #f))))

(define (md-destinations/resolve pane path)
  (let ([file (buffer-path pane)])
    (cond
      [file (path-join (path-parent file) path)]
      [(path-absolute? path) path]
      [else #f])))

(define md-destinations/plain (regex "^[^\\s()]*$"))

;;; See docs/links.md's "Destinations".
(define (md-destinations/bare-depth text)
  (cond
    [(string-prefix? "<" text) #f]
    [(pair? (string-matches text md-destinations/plain)) 0]
    [else
     (let ([end (string-length text)])
       (let loop ([i 0] [depth 0])
         (if (= i end)
             depth
             (let ([c (string-ref text i)])
               (cond [(char-whitespace? c) #f]
                     [(char=? c #\() (loop (+ i 1) (+ depth 1))]
                     [(char=? c #\)) (and (> depth 0) (loop (+ i 1) (- depth 1)))]
                     [else (loop (+ i 1) depth)])))))]))

(define (md-destinations/bare? text)
  (and (not (equal? text ""))
       (equal? (md-destinations/bare-depth text) 0)))

(define (md-destinations/angle-safe? text)
  (not (or (string-contains text "<")
           (string-contains text ">")
           (string-contains text "\n"))))

(define (md-destinations/encode text)
  (cond [(md-destinations/bare? text) text]
        [(md-destinations/angle-safe? text) (string-append "<" text ">")]
        [else #f]))

(define (md-destinations/hex-digit byte)
  (cond [(<= 48 byte 57) (- byte 48)]
        [(<= 65 byte 70) (- byte 55)]
        [(<= 97 byte 102) (- byte 87)]
        [else #f]))

;;; See docs/links.md's "Following links".
(define (md-destinations/decode text)
  (if (string-contains text "%")
      (let loop ([bytes (let ([encoded (string->utf8 text)])
                          (map (lambda (i) (bytevector-u8-ref encoded i))
                               (iota (bytevector-length encoded))))]
                 [out '()])
        (cond
          [(null? bytes)
           (guard (_ (#t (error (string-append "markdown: " text " is not valid percent-encoded UTF-8"))))
             (utf8->string (apply bytevector (reverse out))))]
          [(and (= (car bytes) 37) (pair? (cdr bytes)) (pair? (cddr bytes))
                (let ([high (md-destinations/hex-digit (cadr bytes))]
                      [low (md-destinations/hex-digit (caddr bytes))])
                  (and high low (+ (* 16 high) low))))
           => (lambda (byte) (loop (cdddr bytes) (cons byte out)))]
          [else (loop (cdr bytes) (cons (car bytes) out))]))
      text))
