# Assumptions

Where the public SNAP documents are silent or disagree, Tiru picks one reading and lists it here.

| No. | Question | Choice | Why |
|---|---|---|---|
| 1 | How is a signature written in `X-SIGNATURE`? | Base64 | No encoding was found in the parts of the [security standard](https://apidevportal.aspi-indonesia.or.id/docs/standar-teknis-keamanan) that were read; its samples look like hex. Public client libraries such as [snap-signature](https://github.com/FSA-G/snap-signature) should be compared before release |
| 2 | Which key signs a transaction without a token? | The RSA private key | The standard writes `clientSecret`, which cannot be an RSA key |
| 3 | What does "minify" do? | Removes whitespace outside JSON strings, nothing else | The standard names the step but does not define it |
